import 'dart:async' show Completer;

import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/rcmd_source.dart';
import 'package:kilikili/pages/common/common_controller.dart'
    show RefreshImplMixin;
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_video_rcmd.dart';
import 'package:kilikili/utils/extension/scroll_controller_ext.dart';
import 'package:kilikili/utils/storage_pref.dart';

class RcmdController extends CommonListController with RefreshImplMixin {
  late bool enableSaveLastData = Pref.enableSaveLastData;

  /// 可在设置页切换后立即生效，无需重启
  RcmdSource rcmdSource = Pref.rcmdSource;

  @override
  bool get isEnd => false;

  // ---- 一次刷新至少一屏（#263、#282）----
  //
  // 默认的 app 推荐接口没有 `ps` 参数，每次约 10 条，大屏一屏放不下。刷新时
  // 要攒够「一屏容量」再一次性换上列表。「攒多少、最多请求几次、中途失败
  // 用不用已攒到的」在 Rust（#336，`bili_api::video_rcmd::fetch`），这里只
  // 把容量作为 `minCount` 传过去。「一屏容量」依赖布局，留在宿主（见 view
  // 的 `_reportCapacity`）。

  /// 一屏可容纳的卡片数，由页面按网格布局算出；视口尺寸、dpi、列宽设置
  /// 变化时页面会重新上报，值不变则沿用。
  int? screenCapacity;
  final _capacityReady = Completer<int>();

  /// 首次加载时页面还没上报容量，最多等这么久，超时就按单次请求处理。
  static const Duration _capacityWait = Duration(milliseconds: 500);

  int get _loadedCount => switch (loadingState.value) {
    Success(:final List? response) => response?.length ?? 0,
    _ => 0,
  };

  /// 页面上报新的一屏容量。变大时（如折叠屏展开、转屏）列表不够一屏就
  /// 接着往后加载，补满为止（这时不是刷新，追加在末尾即可）。
  void updateScreenCapacity(int capacity) {
    if (capacity == screenCapacity) return;
    screenCapacity = capacity;
    if (!_capacityReady.isCompleted) {
      _capacityReady.complete(capacity);
      return;
    }
    _topUpAfterResize(capacity);
  }

  Future<void> _topUpAfterResize(int capacity) async {
    if (isClosed || isLoading || !_hasData || _loadedCount >= capacity) return;
    isLoading = true;
    try {
      final res = await RustVideoRcmd.fetch(
        source: rcmdSource,
        freshIdx: page,
        minCount: capacity - _loadedCount,
      );
      if (isClosed) return;
      if (res case Success(:final response) when response.items.isNotEmpty) {
        page += response.consumed;
        if (loadingState.value case Success(response: final List current)) {
          current.addAll(response.items);
          loadingState.refresh();
        }
      }
    } finally {
      isLoading = false;
    }
  }

  @override
  Future<void> queryData([bool isRefresh = true]) async {
    if (!isRefresh) return super.queryData(false);
    if (isLoading) return;
    isLoading = true;
    try {
      final capacity =
          screenCapacity ??
          await _capacityReady.future.timeout(
            _capacityWait,
            onTimeout: () => 0,
          );
      // 攒够一屏前不动列表；攒屏循环在 Rust。capacity 为 0（还没上报）时
      // 退化成单次请求。
      final res = await RustVideoRcmd.fetch(
        source: rcmdSource,
        freshIdx: page,
        minCount: capacity,
      );
      if (isClosed) return;
      final fresh = <dynamic>[];
      Error? failure;
      switch (res) {
        case Success(:final response):
          fresh.addAll(response.items);
          page += response.consumed;
        case final Error error:
          failure = error;
        default:
          break;
      }
      if (fresh.isEmpty) {
        // 一条也没拿到：与基类刷新同样处理（保留上次数据时吞掉错误）。
        if (!handleError(failure?.errMsg)) {
          loadingState.value = failure ?? Success(fresh);
        }
        return;
      }
      // 中途失败也用已攒到的部分，不因后几次请求失败丢掉整次刷新。
      _appendLastData(fresh);
      loadingState.value = Success(fresh);
    } finally {
      isLoading = false;
    }
  }

  @override
  void onInit() {
    super.onInit();
    page = 0;
    queryData();
  }

  bool get _hasData => switch (loadingState.value) {
    Success(:final List response) => response.isNotEmpty,
    _ => false,
  };

  /// 加载更多：单次请求（`minCount: 0`）。基类在成功且非空时 `page++`，
  /// 与 Rust 返回的 `consumed`（此时恒为 1）一致。
  @override
  Future<LoadingState> customGetData() async {
    final res = await RustVideoRcmd.fetch(
      source: rcmdSource,
      freshIdx: page,
      minCount: 0,
    );
    return switch (res) {
      Success(:final response) => Success(response.items),
      final Error e => e,
      _ => const Error('请求失败'),
    };
  }

  /// 「保留上次数据」只在已有数据时吞掉错误。首屏没有数据时吞掉，
  /// 页面会一直停在骨架屏，既不显示错误也没有重试按钮。
  @override
  bool handleError(String? errMsg) {
    return enableSaveLastData && _hasData;
  }

  /// 「保留上次数据」：新卡在前，旧卡接在后面。
  void _appendLastData(List fresh) {
    if (!enableSaveLastData) return;
    if (loadingState.value case Success(:final response)) {
      if (response != null && response.isNotEmpty) {
        fresh.addAll(
          response.take(RustVideoRcmd.keepLastCount(response.length)),
        );
      }
    }
  }

  @override
  Future<void> onRefresh() {
    page = 0;
    isEnd = false;
    return queryData();
  }

  void toTopAndRefresh() {
    scrollController.jumpToTop();
    showRefresh();
  }
}
