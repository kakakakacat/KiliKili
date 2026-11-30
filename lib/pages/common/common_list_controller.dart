import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_controller.dart';
import 'package:kilikili/services/rust/rust_list_retry.dart';
import 'package:get/get.dart';

abstract class CommonListController<R, T> extends CommonController<R, T> {
  int page = 1;
  bool isEnd = false;
  bool get endIfNullOrEmpty => true;
  bool get hasFooter => false;

  @override
  Rx<LoadingState<List<T>?>> loadingState =
      LoadingState<List<T>?>.loading().obs;

  void handleListResponse(List<T> dataList) {}

  List<T>? getDataList(R response) {
    return response as List<T>?;
  }

  void checkIsEnd(int length) {}

  @override
  Future<void> queryData([bool isRefresh = true]) async {
    if (isLoading || (!isRefresh && isEnd)) return;
    isLoading = true;
    try {
      await _queryWithAutoRetry(isRefresh);
    } finally {
      isLoading = false;
    }
  }

  /// 取一页；失败或首屏为空时按 Rust 的规则自动重试（#376），重试期间
  /// 页面保持原样（首屏仍是加载中），次数用完才把错误 / 空态摆出来。
  Future<void> _queryWithAutoRetry(bool isRefresh) async {
    for (var retries = 0; ; retries++) {
      final LoadingState<R> res = await customGetData();
      if (isClosed) return;
      if (res case Success(:final response)) {
        if (!customHandleResponse(isRefresh, res)) {
          final dataList = getDataList(response);
          if (dataList == null || dataList.isEmpty) {
            if (isRefresh &&
                await _waitForAutoRetry(
                  emptyFirstPage: true,
                  retriesDone: retries,
                )) {
              if (isClosed) return;
              continue;
            }
            if (endIfNullOrEmpty) isEnd = true;
            if (isRefresh) {
              loadingState.value = Success(dataList);
            } else if (hasFooter) {
              loadingState.refresh();
            }
            return;
          }
          handleListResponse(dataList);
          if (isRefresh) {
            checkIsEnd(dataList.length);
            loadingState.value = Success(dataList);
          } else if (loadingState.value case Success(:final response)) {
            response!.addAll(dataList);
            checkIsEnd(response.length);
            loadingState.refresh();
          }
        }
        page++;
        return;
      }
      final error = res is Error ? res : null;
      if (await _waitForAutoRetry(
        emptyFirstPage: false,
        errorCode: error?.code,
        retriesDone: retries,
      )) {
        if (isClosed) return;
        continue;
      }
      if (isRefresh && !handleError(error?.errMsg)) {
        loadingState.value = res as Error;
      }
      return;
    }
  }

  /// 规则说要重试就等够时间再返回 true；不重试返回 false。
  Future<bool> _waitForAutoRetry({
    required bool emptyFirstPage,
    int? errorCode,
    required int retriesDone,
  }) async {
    final delay = RustListRetry.delay(
      emptyFirstPage: emptyFirstPage,
      errorCode: errorCode,
      retriesDone: retriesDone,
    );
    if (delay == null) return false;
    await Future<void>.delayed(delay);
    return true;
  }

  @override
  Future<void> onRefresh() {
    page = 1;
    isEnd = false;
    return super.onRefresh();
  }

  @override
  Future<void> onReload() {
    loadingState.value = LoadingState<List<T>?>.loading();
    return super.onReload();
  }
}
