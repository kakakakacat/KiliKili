import 'package:kilikili/common/constants.dart';
import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/rust/api/cast.dart' as rust_api;
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:flutter/foundation.dart';

/// 投屏取流（#390）。**typed 直连，没有第二条路**：基线
/// `VideoHttp.tvPlayUrl` 随本切片删除（ADR-011 决策四）。
///
/// 请求面、UGC / PGC 的二选一与 `qn` 缺省值都在
/// `bili_api::tv_play_url`；这里只按 video 账号取凭据交过去。
///
/// DLNA 的发现与控制不经过这里，`lib/pages/dlna/view.dart` 直接调
/// `lib/rust/api/cast.dart`：那几条没有凭据要取，再包一层只是转手。
abstract final class RustCast {
  /// 与基线 `BaseOptions` 一致的超时（`lib/http/init.dart`）。
  static const int _timeoutMs = 10000;

  static const String _notReady = 'Rust Core 未就绪，无法投屏';

  /// 第一段整段流的候选地址；空列表表示这一集不支持投屏。
  static Future<LoadingState<List<String>>> tvPlayUrl({
    required int cid,
    required int aid,
    int? epId,
    int? qn,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      // 账号必须是 video（`ApiType.apiTypeSet`，与取流同一个）。主机是
      // api.bilibili.com，所以基线的拦截器照样补了 Cookie 与账号头。
      final account = Accounts.video;
      final res = await rust_api.fetchTvPlayUrl(
        baseUrl: HttpString.apiBaseUrl,
        request: rust_api.TvPlayUrlRequest(
          cid: cid,
          aid: aid,
          epId: epId,
          qn: qn,
        ),
        appkey: Constants.appKey,
        appsec: Constants.appSec,
        accessKey: account.accessKey,
        ts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
        cookie: await RustRequest.cookieFor(account, Api.tvPlayUrl),
        headers: RustRequest.headersFor(account),
        timeoutMs: BigInt.from(_timeoutMs),
        transport: RustTransport.current(),
      );
      final data = res.data;
      if (data == null) {
        return Error(res.errorDetail ?? '投屏取流失败', code: res.errorCode);
      }
      return Success(data);
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 投屏取流出错: $e\n$st');
      return Error('$e');
    }
  }
}
