import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_live.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/services/rust/rust_live_write.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart' show TabController;

class LiveAreaController
    extends CommonListController<List<LiveAreaGroup>?, LiveAreaGroup>
    with GetSingleTickerProviderStateMixin {
  late final isLogin = Accounts.main.isLogin;

  late final isEditing = false.obs;
  late final favInfo = {};

  TabController? tabController;

  @override
  void onInit() {
    super.onInit();
    if (isLogin) {
      queryFavTags();
    }
    queryData();
  }

  @override
  Future<void> onRefresh() {
    if (isLogin) {
      queryFavTags();
    }
    return super.onRefresh();
  }

  @override
  bool customHandleResponse(
    bool isRefresh,
    Success<List<LiveAreaGroup>?> response,
  ) {
    assert(tabController == null);
    final length = response.response?.length;
    if (length != null && length != 0) {
      tabController = TabController(length: length, vsync: this);
    }
    return super.customHandleResponse(isRefresh, response);
  }

  Rx<LoadingState<List<LiveArea>>> favState =
      LoadingState<List<LiveArea>>.loading().obs;

  @override
  Future<LoadingState<List<LiveAreaGroup>?>> customGetData() =>
      RustLive.areaList();

  Future<void> queryFavTags() async {
    favState.value = await RustLive.favTags();
  }

  Future<void> setFavTag() async {
    if (favState.value case Success(:final response)) {
      final res = await RustLiveWrite.setFavTag(
        response.map((e) => e.id).join(','),
      );
      if (res.isSuccess) {
        isEditing.toggle();
        SmartDialog.showToast('设置成功');
      } else {
        res.toast();
      }
    } else {
      isEditing.toggle();
    }
  }

  void onEdit() {
    if (isEditing.value) {
      setFavTag();
    } else {
      isEditing.toggle();
    }
  }

  @override
  void onClose() {
    tabController?.dispose();
    tabController = null;
    super.onClose();
  }
}
