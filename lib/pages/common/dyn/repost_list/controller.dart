import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/rust/api/dyn_list.dart' show RepostItem, RepostListPage;
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:get/get.dart';

class DynRepostController
    extends CommonListController<RepostListPage, RepostItem> {
  DynRepostController(this.id, {int count = -1}) : count = RxInt(count);
  final String id;

  String? _offset;
  final RxInt count;

  @override
  List<RepostItem>? getDataList(RepostListPage response) {
    _offset = response.offset;
    count.value = response.totalCount.toInt();
    if (!response.hasMore) {
      isEnd = true;
    }
    return response.items;
  }

  @override
  Future<LoadingState<RepostListPage>> customGetData() =>
      RustDynamic.repostList(dynamicId: id, offset: _offset);

  @override
  Future<void> onRefresh() {
    _offset = null;
    return super.onRefresh();
  }
}
