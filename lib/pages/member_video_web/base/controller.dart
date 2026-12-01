import 'package:kilikili/common/widgets/scroll_physics.dart' show ReloadMixin;
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_space.dart' show spaceWebIsEnd;
import 'package:get/get.dart';

const int ps = 30;

abstract class BaseVideoWebCtr<R, T, V> extends CommonListController<R, T>
    with ReloadMixin {
  final int mid = Get.arguments['mid'];

  int? totalPage;
  int? count;
  Rx<V> get order;

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  void checkIsEnd(int length) {
    // 到底判定在 `bili_domain::space_rules`（#457）。
    if (spaceWebIsEnd(
      page: page,
      totalPages: totalPage,
      count: count,
      loaded: length,
    )) {
      isEnd = true;
    }
  }

  void queryBySort(V value) {
    if (isLoading) return;
    order.value = value;
    onReload();
  }

  void jumpToPage(int page) {
    isEnd = false;
    reload = true;
    this.page = page;
    loadingState.value = LoadingState.loading();
    queryData();
  }

  @override
  Future<void> onReload() {
    reload = true;
    return super.onReload();
  }
}
