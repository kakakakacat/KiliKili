import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/rust/api/dyn_publish.dart' as rust_api;
import 'package:kilikili/rust/api/video_write.dart' show VideoWriteContext;
import 'package:kilikili/rust/api/write.dart' show WriteResult;
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/wbi_sign.dart';
import 'package:flutter/foundation.dart';

export 'package:kilikili/rust/api/dyn_publish.dart'
    show
        DynCreatedData,
        DynEditItem,
        DynEditKind,
        DynPubPic,
        DynPublishDraft,
        DynReplyOption,
        DynRepostNode,
        DynRepostSource,
        DynRepostTarget,
        DynEditSourceNode,
        DynSeedKind,
        dynEditSeedItems,
        dynEditReplyClosed,
        dynTimerPubDefault,
        dynTimerPubOk;

/// 发布 / 转发 / 编辑 / 删除动态与评论区开关（#489）。
///
/// 基线 `DynamicsHttp.createDynamic` / `editDyn`、`MsgHttp.removeDynamic`、
/// `ReplyHttp.replySubjectModify` 已随本次迁移删除（ADR-011 决策四）。请求在
/// `bili_api::dyn_publish`；正文节点、`scene`、`option`、`upload_id` 的组装在
/// `bili_domain::dyn_publish`，宿主只把编辑器里的段落原样交过去。
abstract final class RustDynPublish {
  static const int _timeoutMs = 10000;
  static const String _notReady = 'Rust Core 未就绪，该功能暂不可用';

  /// Cookie + csrf 的上下文；账号按 `Api.*` 常量查（全落主账号）。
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

  /// 发新动态或转发。[repost] 为空就是发新动态。
  static Future<LoadingState<rust_api.DynCreatedData>> create({
    required rust_api.DynPublishDraft draft,
    rust_api.DynRepostTarget? repost,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.createDynamic(
        context: await _context(Api.createDynamic),
        mid: Accounts.main.mid,
        draft: draft,
        repost: repost,
      );
      if (r.errorKind == null) {
        return Success(
          r.data ?? const rust_api.DynCreatedData(),
        );
      }
      return Error(r.errorDetail ?? '发布失败', code: r.errorCode);
    } catch (e, st) {
      return _crashed('发布动态', e, st);
    }
  }

  /// 编辑动态。[repostDynId] 是被编辑的这条转发所转的原动态。
  static Future<LoadingState<void>> edit({
    required Object dynId,
    Object? repostDynId,
    required rust_api.DynPublishDraft draft,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await WbiSign.getWbiKeys();
    if (mixinKey.isEmpty) return const Error('WBI 签名密钥获取失败');
    try {
      final r = await rust_api.editDynamic(
        context: await _context(Api.editDyn),
        mid: Accounts.main.mid,
        dynId: dynId.toString(),
        repostDynId: repostDynId?.toString(),
        draft: draft,
        mixinKey: mixinKey,
        wts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
      );
      return _fold(r, '编辑失败');
    } catch (e, st) {
      return _crashed('编辑动态', e, st);
    }
  }

  /// 删除动态。
  static Future<LoadingState<void>> remove({required Object dynIdStr}) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.removeDynamic(
        context: await _context(Api.removeDynamic),
        dynIdStr: dynIdStr.toString(),
      );
      return _fold(r, '删除失败');
    } catch (e, st) {
      return _crashed('删除动态', e, st);
    }
  }

  /// 评论区开关 / 精选。成功时给服务端的提示（可能为空）。
  static Future<LoadingState<String?>> replySubjectModify({
    required int oid,
    required int type,
    required int action,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.replySubjectModify(
        context: await _context(Api.replySubjectModify),
        oid: oid,
        replyType: type,
        action: action,
      );
      if (r.errorKind == null) return Success(r.toast);
      return Error(r.errorDetail ?? '设置失败', code: r.errorCode);
    } catch (e, st) {
      return _crashed('评论区设置', e, st);
    }
  }
}
