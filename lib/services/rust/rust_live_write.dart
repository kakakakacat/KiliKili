import 'package:kilikili/common/constants.dart';
import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/rust/api/live.dart' as rust_live;
import 'package:kilikili/rust/api/live_write.dart' as rust_api;
import 'package:kilikili/rust/api/video_write.dart' show VideoWriteContext;
import 'package:kilikili/rust/api/write.dart' show WriteResult;
import 'package:kilikili/services/rust/rust_live.dart' show LiveShieldUser;
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/accounts/account.dart';
import 'package:kilikili/utils/wbi_sign.dart';
import 'package:flutter/foundation.dart';

/// 直播写操作（#563）：发弹幕、点赞上报、屏蔽词 / 屏蔽用户、举报弹幕与
/// 醒目留言、首页卡片「不感兴趣」、保存「我的常用」分区。
///
/// 基线 `LiveHttp`（`lib/http/live.dart`）已随本次迁移删除（ADR-011 决策四，
/// 不留降级开关）；没有调用点的 `liveSetSilent` 一并删掉。请求在
/// `bili_api::live_write`，举报理由表在 `bili_domain::live`，Slint 宿主用同
/// 一套。
///
/// 账号按 `Api.*` 常量查接口表：点赞上报落「记录观看」账号、不感兴趣落
/// 「推荐」账号，其余落主账号——与基线各调用点取的账号一致。
abstract final class RustLiveWrite {
  static const int _timeoutMs = 10000;
  static const String _notReady = 'Rust Core 未就绪，该功能暂不可用';

  /// 与 [RustLive] 相同的 app 版本号，改一处要一起改。
  static const int _build = 8430300;
  static const String _version = '8.43.0';

  /// Cookie + csrf 的上下文，主机是直播主机。
  static Future<VideoWriteContext> _context(String endpoint) async {
    final account = RustRequest.accountFor(endpoint);
    return VideoWriteContext(
      baseUrl: HttpString.liveBaseUrl,
      cookie: await RustRequest.cookieFor(account, endpoint),
      csrf: RustRequest.csrfFor(account),
      headers: RustRequest.headersFor(account),
      timeoutMs: BigInt.from(_timeoutMs),
      transport: RustTransport.current(),
    );
  }

  static rust_live.LiveAppIdentity _identity(Account account) =>
      rust_live.LiveAppIdentity(
        appkey: Constants.appKey,
        appsec: Constants.appSec,
        build: _build,
        version: _version,
        statistics: Constants.statisticsApp,
        userAgent: Constants.userAgentApp,
        buvid: account.buvid,
        traceId: Constants.traceId,
        accessKey: account.accessKey,
        loggedIn: account.isLogin,
        ts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
      );

  static LoadingState<void> _fold(WriteResult r) => r.errorKind == null
      ? const Success(null)
      : Error(r.errorDetail ?? '操作失败', code: r.errorCode);

  static LoadingState<T> _crashed<T>(String what, Object e, StackTrace st) {
    if (kDebugMode) debugPrint('[rust] $what出错: $e\n$st');
    return Error('$e');
  }

  static Future<LoadingState<void>> _run(
    String what,
    Future<WriteResult> Function() call,
  ) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      return _fold(await call());
    } catch (e, st) {
      return _crashed(what, e, st);
    }
  }

  /// 发一条直播弹幕。表情弹幕传 [dmType] 与 [emoticonOptions]。
  static Future<LoadingState<void>> sendMsg({
    required int roomId,
    required String msg,
    int? dmType,
    String? emoticonOptions,
    int replyMid = 0,
    String replyDmid = '',
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await WbiSign.getWbiKeys();
    if (mixinKey.isEmpty) return const Error('WBI 密钥获取失败，请稍后重试');
    return _run(
      '发直播弹幕',
      () async => rust_api.sendLiveMsg(
        context: await _context(Api.sendLiveMsg),
        mixinKey: mixinKey,
        roomId: roomId,
        msg: msg,
        dmType: dmType,
        emoticonOptions: emoticonOptions,
        replyMid: replyMid,
        replyDmid: replyDmid,
      ),
    );
  }

  /// 点赞上报。[clickTime] 是这一轮连点的次数。
  static Future<LoadingState<void>> likeReport({
    required int clickTime,
    required int roomId,
    required int uid,
    int? anchorId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await WbiSign.getWbiKeys();
    if (mixinKey.isEmpty) return const Error('WBI 密钥获取失败，请稍后重试');
    return _run(
      '直播点赞',
      () async => rust_api.liveLikeReport(
        context: await _context(Api.liveLikeReport),
        mixinKey: mixinKey,
        clickTime: clickTime,
        roomId: roomId,
        uid: uid,
        anchorId: anchorId,
      ),
    );
  }

  static Future<LoadingState<void>> addShieldKeyword(String keyword) => _run(
    '添加屏蔽词',
    () async => rust_api.addLiveShieldKeyword(
      context: await _context(Api.addShieldKeyword),
      keyword: keyword,
    ),
  );

  static Future<LoadingState<void>> delShieldKeyword(String keyword) => _run(
    '删除屏蔽词',
    () async => rust_api.delLiveShieldKeyword(
      context: await _context(Api.delShieldKeyword),
      keyword: keyword,
    ),
  );

  /// 屏蔽一个用户。[uid] 原样发出（屏蔽页的输入框可以填任意文本）。
  static Future<LoadingState<LiveShieldUser>> shieldUser({
    required String uid,
    required int roomId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final r = await rust_api.shieldLiveUser(
        context: await _context(Api.liveShieldUser),
        uid: uid,
        roomId: roomId,
      );
      final data = r.data;
      if (r.errorKind == null && data != null) return Success(data);
      return Error(r.errorDetail ?? '操作失败', code: r.errorCode);
    } catch (e, st) {
      return _crashed('屏蔽用户', e, st);
    }
  }

  static Future<LoadingState<void>> unshieldUser({
    required int uid,
    required int roomId,
  }) => _run(
    '解除屏蔽',
    () async => rust_api.unshieldLiveUser(
      context: await _context(Api.liveShieldUser),
      uid: uid,
      roomId: roomId,
    ),
  );

  /// 举报一条直播弹幕。[reasonId] 取 [reportOptions] 的码。
  static Future<LoadingState<void>> dmReport({
    required int roomId,
    required int mid,
    required String msg,
    required int reasonId,
    required int dmType,
    required Object idStr,
    required Object ts,
    required Object sign,
  }) => _run(
    '举报直播弹幕',
    () async => rust_api.liveDmReport(
      context: await _context(Api.liveDmReport),
      roomId: roomId,
      mid: mid,
      msg: msg,
      reasonId: reasonId,
      dmType: dmType,
      idStr: idStr.toString(),
      ts: ts.toString(),
      sign: sign.toString(),
    ),
  );

  /// 举报一条醒目留言。[reasonId] 同 [dmReport]。
  static Future<LoadingState<void>> superChatReport({
    required int id,
    required int roomId,
    required int uid,
    required String msg,
    required int reasonId,
    required int ts,
    required String token,
  }) => _run(
    '举报醒目留言',
    () async => rust_api.liveSuperChatReport(
      context: await _context(Api.superChatReport),
      id: id,
      roomId: roomId,
      uid: uid,
      msg: msg,
      reasonId: reasonId,
      ts: ts,
      token: token,
    ),
  );

  /// 保存「我的常用」分区。[ids] 是逗号分隔的分区 id。
  static Future<LoadingState<void>> setFavTag(String ids) => _run(
    '保存常用分区',
    () async => rust_api.setLiveFavTag(
      context: await _context(Api.setLiveFavTag),
      identity: _identity(RustRequest.accountFor(Api.setLiveFavTag)),
      tags: ids,
    ),
  );

  /// 首页直播卡片「不感兴趣」。
  static Future<LoadingState<void>> feedback({
    required int roomId,
    required int id,
    required String idType,
  }) => _run('直播不感兴趣', () async {
    final account = RustRequest.accountFor(Api.liveFeedback);
    return rust_api.liveFeedback(
      context: rust_live.LiveContext(
        baseUrl: HttpString.liveBaseUrl,
        cookie: await RustRequest.cookieFor(account, Api.liveFeedback),
        headers: RustRequest.headersFor(account),
        timeoutMs: BigInt.from(_timeoutMs),
        transport: RustTransport.current(),
      ),
      identity: _identity(account),
      roomId: roomId,
      id: id,
      idType: idType,
    );
  });

  /// 直播举报理由表（`autoWrapReportDialog` 的形状：组名 → 码 → 文案）。
  static Map<String, Map<int, String>> reportOptions() => {
    '': {for (final r in rust_api.liveReportReasons()) r.code: r.label},
  };

  /// 选了理由之后是否显示补充说明框（直播举报恒为否）。
  static bool reportWithContent(int? reason) =>
      rust_api.liveReportWithContent(reason: reason);
}
