import 'package:kilikili/rust/api/dyn_feed.dart' as feed_api;
import 'package:kilikili/services/rust/dyn_feed_compat.dart';
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_dyn_publish.dart';
import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';

class MemberDynamicsController
    extends CommonListController<feed_api.DynFeedData, DynamicItemModel> {
  MemberDynamicsController(this.mid);
  int mid;
  String offset = '';

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  Future<void> onRefresh() {
    offset = '';
    return super.onRefresh();
  }

  @override
  Future<void> queryData([bool isRefresh = true]) {
    if (!isRefresh && (isEnd || offset == '-1')) {
      return Future.syncValue(null);
    }
    return super.queryData(isRefresh);
  }

  @override
  List<DynamicItemModel>? getDataList(feed_api.DynFeedData response) {
    offset = response.offset?.isNotEmpty == true ? response.offset! : '-1';
    if (response.hasMore == false) {
      isEnd = true;
    }
    // 基线：服务端没给 items 时为 null，由基类判到底。
    return response.items.isEmpty ? null : response.toItemModels();
  }

  /// 请求、屏蔽词 / 带货过滤与「整页被滤光就续取」都在 Rust（#486）。
  @override
  Future<LoadingState<feed_api.DynFeedData>> customGetData() =>
      RustDynamic.spaceDynamic(
        mid: mid,
        offset: offset,
        banWord: Pref.banWordForDyn,
        antiGoods: Pref.antiGoodsDyn,
      );

  Future<void> onRemove(dynamic dynamicId) async {
    final res = await RustDynPublish.remove(dynIdStr: dynamicId);
    if (res.isSuccess) {
      loadingState
        ..value.data!.removeWhere((item) => item.idStr == dynamicId)
        ..refresh();
      SmartDialog.showToast('删除成功');
    } else {
      res.toast();
    }
  }

  Future<void> onSetTop(bool isTop, Object dynamicId) async {
    final res = await RustDynamic.top(dynamicId: dynamicId, setTop: !isTop);
    if (res.errorKind == null) {
      List<DynamicItemModel> list = loadingState.value.data!;
      list[0].modules
        ..moduleTag = null
        ..moduleAuthor?.isTop = false;
      if (isTop) {
        loadingState.refresh();
        SmartDialog.showToast('取消置顶成功');
      } else {
        final item = list.firstWhere((item) => item.idStr == dynamicId);
        item.modules
          ..moduleTag = ModuleTag(text: '置顶')
          ..moduleAuthor?.isTop = true;
        list
          ..remove(item)
          ..insert(0, item);
        loadingState.refresh();
        SmartDialog.showToast('置顶成功');
      }
    } else {
      SmartDialog.showToast(res.errorDetail ?? '动态置顶失败');
    }
  }
}
