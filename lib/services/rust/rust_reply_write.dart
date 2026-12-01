import 'dart:convert';

import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/rust/api/reply_write.dart' as rust_api;
import 'package:kilikili/rust/api/video_write.dart' show VideoWriteContext;
import 'package:kilikili/rust/api/write.dart' show WriteResult;
import 'package:kilikili/services/rust/rust_reply_grpc.dart';
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/storage.dart';
import 'package:flutter/foundation.dart';

export 'package:kilikili/rust/api/reply_write.dart'
    show ReplyMenuFlags, ReplyReportGroup, ReplyVoteState;

/// 评论区写操作（#386）：点赞、点踩、置顶、举报、发评论。
///
/// 基线 `ReplyHttp` 的这四条与 `VideoHttp.replyAdd` 已随本次迁移删除
/// （ADR-011 决策四，不留降级开关）。请求在 `bili_api::reply_write`，规则
/// （赞踩后的本地状态、菜单项、举报理由表、回复前缀）在
/// `bili_domain::reply_action`，Slint 宿主用同一套。
///
/// 删除评论早在 S4 就迁了，见 `RustVideoWrite.replyDel`。
abstract final class RustReplyWrite {
  static const int _timeoutMs = 10000;
  static const String _notReady = 'Rust Core 未就绪，该功能暂不可用';

  /// Cookie + 表单 csrf 的上下文；账号按 `Api.*` 常量查（全落主账号）。
  static Future<VideoWriteContext> _context(String endpoint) async {
    final account = RustRequest.accountFor(endpoint);
    return VideoWriteContext(
      baseUrl: HttpString.apiBaseUrl,
      cookie: await RustRequest.cookieFor(account, endpoint),
      csrf: RustRequest.csrfFor(account),
      headers: RustRequest.headersFor(account),
      timeoutMs: BigInt.from(_timeoutMs),
      transport: RustTransport.current(),
    );
  }

  static LoadingState<void> _fold(WriteResult r, String fallback) =>
      r.errorKind == null
      ? const Success(null)
      : Error(r.errorDetail ?? fallback, code: r.errorCode);

  static LoadingState<T> _crashed<T>(String what, Object e, StackTrace st) {
    if (kDebugMode) debugPrint('[rust] $what出错: $e\n$st');
    return Error('$e');
  }

  /// 点赞 / 取消。[like] 是目标状态（`action != 1`）。
  static Future<LoadingState<void>> like({
    required int type,
    required int oid,
    required int rpid,
    required bool like,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.likeReply(
        context: await _context(Api.likeReply),
        replyType: type,
        oid: oid,
        rpid: rpid,
        like: like,
      );
      return _fold(r, '操作失败');
    } catch (e, st) {
      return _crashed('评论点赞', e, st);
    }
  }

  /// 点踩 / 取消。[hate] 是目标状态（`action != 2`）。
  static Future<LoadingState<void>> hate({
    required int type,
    required int oid,
    required int rpid,
    required bool hate,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.hateReply(
        context: await _context(Api.hateReply),
        replyType: type,
        oid: oid,
        rpid: rpid,
        hate: hate,
      );
      return _fold(r, '操作失败');
    } catch (e, st) {
      return _crashed('评论点踩', e, st);
    }
  }

  /// 置顶（[top] 为 true）或取消置顶。
  static Future<LoadingState<void>> top({
    required int type,
    required int oid,
    required int rpid,
    required bool top,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.replyTop(
        context: await _context(Api.replyTop),
        replyType: type,
        oid: oid,
        rpid: rpid,
        top: top,
      );
      return _fold(r, '操作失败');
    } catch (e, st) {
      return _crashed('评论置顶', e, st);
    }
  }

  /// 举报。`Unsafe`，不重发。
  static Future<LoadingState<void>> report({
    required int rpid,
    required int oid,
    required int reasonType,
    bool banUid = true,
    String? reasonDesc,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.replyReport(
        context: await _context(Api.replyReport),
        oid: oid,
        rpid: rpid,
        reason: reasonType,
        content: reasonDesc,
        banUid: banUid,
      );
      return _fold(r, '举报失败');
    } catch (e, st) {
      return _crashed('举报评论', e, st);
    }
  }

  /// 发评论（`Unsafe`，不重发）。
  ///
  /// [replyTo] 是被回复的那条：回复楼里别人时，正文前的「回复 @xx :」由
  /// Rust 按它的 `root` 决定加不加。成功后把服务端回的那条存进本地评论
  /// 缓存（平台存储，留在宿主；先确认远端成功再写，ADR-013 决策八）。
  static Future<LoadingState<ReplyEntity?>> add({
    required int type,
    required int oid,
    required String message,
    int? root,
    int? parent,
    ReplyEntity? replyTo,
    List? pictures,
    bool syncToDynamic = false,
    Map<String, int>? atNameToMid,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.replyAdd(
        context: await _context(Api.replyAdd),
        replyType: type,
        oid: oid,
        root: root ?? 0,
        parent: parent ?? 0,
        message: message,
        replyToName: replyTo?.member.name,
        replyToRoot: replyTo?.root ?? 0,
        atUsers: [
          for (final e in (atNameToMid ?? const {}).entries)
            rust_api.ReplyAtUser(name: e.key, mid: e.value),
        ],
        picturesJson: pictures == null ? null : jsonEncode(pictures),
        syncToDynamic: syncToDynamic,
      );
      if (r.errorKind != null) {
        return Error(r.errorDetail ?? '发送失败', code: r.errorCode);
      }
      final reply = r.data;
      if (reply != null) {
        if (RustReplyGrpc.encodeStored(reply) case final bytes?) {
          GStorage.reply?.put(reply.id.toString(), bytes);
        }
      }
      return Success(reply);
    } catch (e, st) {
      return _crashed('发表评论', e, st);
    }
  }

  // ------------------------------------------------------------ 规则

  /// 点赞成功之后的本地状态。
  static rust_api.ReplyVoteState afterLike(rust_api.ReplyVoteState s) =>
      rust_api.replyVoteAfterLike(current: s);

  /// 点踩成功之后的本地状态。
  static rust_api.ReplyVoteState afterDislike(rust_api.ReplyVoteState s) =>
      rust_api.replyVoteAfterDislike(current: s);

  /// 长按菜单里与身份有关的几项。
  static rust_api.ReplyMenuFlags menu({
    required int viewerMid,
    required int upMid,
    required int authorMid,
    required bool rootList,
  }) => rust_api.replyMenu(
    viewerMid: viewerMid,
    upMid: upMid,
    authorMid: authorMid,
    rootList: rootList,
  );

  /// 评论举报理由表（`ReportOptions` 的形状：组名 → 码 → 文案）。
  static Map<String, Map<int, String>> commentReportOptions() => {
    for (final g in rust_api.commentReportGroups())
      g.title: {for (final r in g.reasons) r.code: r.label},
  };

  static bool reportWithContent(int? reason) =>
      rust_api.commentReportWithContent(reason: reason);

  static bool reportContentRequired(int? reason) =>
      rust_api.commentReportContentRequired(reason: reason);
}
