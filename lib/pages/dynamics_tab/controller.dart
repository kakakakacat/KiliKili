import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_dyn_publish.dart';
import 'package:kilikili/models/common/dynamic/dynamics_type.dart';
import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/pages/common/common_controller.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/pages/dynamics/controller.dart';
import 'package:kilikili/pages/main/controller.dart';
import 'package:kilikili/rust/api/dyn_feed.dart' as feed_api;
import 'package:kilikili/services/rust/dyn_feed_compat.dart';
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:kilikili/services/account_service.dart';
import 'package:kilikili/utils/extension/scroll_controller_ext.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';

class DynamicsTabController
    extends CommonListController<feed_api.DynFeedData, DynamicItemModel>
    with AccountMixin, RefreshImplMixin {
  DynamicsTabController({required this.dynamicsType});
  final DynamicsTabType dynamicsType;

  String? offset;

  late final mainController = Get.find<MainController>();
  final dynamicsController = Get.find<DynamicsController>();

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  Future<void> onRefresh() {
    if (dynamicsType == .all) {
      mainController.setDynCount();
    }
    offset = null;
    return super.onRefresh();
  }

  @override
  List<DynamicItemModel>? getDataList(feed_api.DynFeedData response) {
    offset = response.offset;
    // 基线：整页为空（服务端没给 items）时返回 null，由基类判到底。
    return response.items.isEmpty ? null : response.toItemModels();
  }

  /// 屏蔽词 / 带货开关每次请求现读设置（动态设置页保存即生效），
  /// 与空间动态、动态搜索（#486）同一来源。
  @override
  Future<LoadingState<feed_api.DynFeedData>> customGetData() =>
      RustDynamic.followFeed(
        tab: dynamicsType.index,
        hostMid: dynamicsController.hostMid,
        offset: offset,
        banWord: Pref.banWordForDyn,
        antiGoods: Pref.antiGoodsDyn,
        tempBanned: dynamicsController.tempBannedList,
      );

  Future<void> onRemove(int index, dynamic dynamicId) async {
    final res = await RustDynPublish.remove(dynIdStr: dynamicId);
    if (res.isSuccess) {
      loadingState
        ..value.data!.removeAt(index)
        ..refresh();
      SmartDialog.showToast('删除成功');
    } else {
      res.toast();
    }
  }

  @override
  Future<void> onReload() {
    scrollController.jumpToTop();
    return super.onReload();
  }

  void onBlock(int index) {
    if (dynamicsType != .up) {
      loadingState
        ..value.data!.removeAt(index)
        ..refresh();
    }
  }

  void onUnfold(DynamicItemModel item, int index) {
    final list = loadingState.value.dataOrNull;
    final ids = item.modules.moduleFold?.ids;
    if (list == null || ids == null) return;
    // 展开哪几条由 Rust 定（`dyn_card::unfold_range`，截到列表末尾）。
    for (final i in feed_api.dynUnfoldRange(
      index: index,
      idsLen: ids.length,
      len: list.length,
    )) {
      list[i].visible = true;
    }
    item.modules.moduleFold = null;
    loadingState.refresh();
  }

  @override
  void onChangeAccount(bool isLogin) => onReload();
}
