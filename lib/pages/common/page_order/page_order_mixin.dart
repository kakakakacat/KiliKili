import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_fav.dart';

mixin PageOrderMixin<R, T> on CommonListController<R, T> {
  int get ps;
  int get count;

  bool _pageDesc = false;
  bool get pageDesc => _pageDesc;

  /// 倒序时 `page = 1`（刷新）落到最后一页、`page++` 往前翻一页；页码怎么
  /// 走在 Rust（`bili_domain::mine::page_order_*`，#424）。
  @override
  set page(int value) {
    if (pageDesc) {
      super.page = value == 1
          ? RustFav.pageOrderFirstPage(count: count, ps: ps)
          : RustFav.pageOrderPrev(super.page);
    } else {
      super.page = value;
    }
  }

  void updatePageOrder(bool value) {
    if (updatePageOrderOnly(value)) return;
    onReload();
  }

  bool updatePageOrderOnly(bool value) {
    if (count == 0) return true;
    _pageDesc = value;
    return false;
  }
}
