import 'package:kilikili/rust/api/list_retry.dart' as rust_api;
import 'package:kilikili/services/rust_core.dart';

/// 列表加载的自动重试规则（#376）。规则在 `bili_domain::list_retry`，
/// 与 Slint 宿主共用。
abstract final class RustListRetry {
  /// 一次加载之后要不要自动重试；要的话返回重试前该等多久。
  ///
  /// [emptyFirstPage] 为 true 表示首屏成功但为空；否则表示失败，
  /// [errorCode] 是接口业务码。[retriesDone] 是这一轮已经重试过的次数。
  /// Rust Core 未就绪时不重试——那时请求本来也发不出去。
  static Duration? delay({
    required bool emptyFirstPage,
    int? errorCode,
    required int retriesDone,
  }) {
    if (!RustCore.isReady) return null;
    final ms = rust_api.listAutoRetryDelayMs(
      emptyFirstPage: emptyFirstPage,
      errorCode: errorCode,
      retriesDone: retriesDone,
    );
    return ms == null ? null : Duration(milliseconds: ms);
  }
}
