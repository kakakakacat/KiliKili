import 'dart:async';

import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/dynamic/dynamics_type.dart';
import 'package:kilikili/pages/common/common_data_controller.dart';
import 'package:kilikili/pages/dynamics_tab/controller.dart';
import 'package:kilikili/rust/api/dyn_read.dart' as read_api;
import 'package:kilikili/services/account_service.dart';
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:kilikili/utils/extension/scroll_controller_ext.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:easy_debounce/easy_throttle.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart' show TabController;

/// UP 主横条当前显示的内容。只是界面容器：首屏 / 翻页 / 到底 / 去重都在
/// Rust（`bili_domain::dyn_up`，#486），这里只把各页拼起来。
class UpPanelState {
  UpPanelState({
    required this.liveCount,
    required this.liveUsers,
    required this.upList,
  });

  final int liveCount;
  final List<read_api.DynUpUser> liveUsers;
  final List<read_api.DynUpUser> upList;

  /// 点过的 UP 不再显示小红点（基线直接改 `UpItem.hasUpdate`），刷新即清空。
  final Set<int> _seenUpdate = {};

  bool hasUpdate(read_api.DynUpUser item) =>
      item.hasUpdate == true && !_seenUpdate.contains(item.mid);

  void markSeen(int mid) => _seenUpdate.add(mid);
}

class DynamicsController
    extends CommonDataController<read_api.DynUpPanelData?, UpPanelState>
    with GetSingleTickerProviderStateMixin, AccountMixin {
  late final TabController tabController;

  final Set<int> tempBannedList = <int>{};

  late int hostMid = -1, currentMid = -1;
  late bool showLiveUp = Pref.expandDynLivePanel;
  late final _showAllUp = Pref.dynamicsShowAllFollowedUp;

  /// 横条的翻页状态，Rust 给什么就原样存什么、下次原样传回。
  late read_api.DynUpCursor _cursor = read_api.dynUpCursorNew(
    showAll: _showAllUp,
  );

  final upPanelPosition = Pref.upPanelPosition;

  @override
  final AccountService accountService = Get.find<AccountService>();

  DynamicsTabController? get controller {
    try {
      return Get.find<DynamicsTabController>(
        tag: DynamicsTabType.values[tabController.index].name,
      );
    } catch (_) {
      return null;
    }
  }

  @override
  void onInit() {
    super.onInit();
    tabController = TabController(
      vsync: this,
      length: DynamicsTabType.values.length,
      initialIndex: Pref.defaultDynamicTypeIndex,
    );
    queryData();
  }

  /// 点横条里的一项（直播中的 UP 除外）。切哪个标签、重取哪些都由 Rust 定
  /// （`bili_domain::dyn_up::select_up`）。
  void onSelectUp(int mid) {
    final s = read_api.dynUpSelect(
      currentMid: currentMid,
      hostMid: hostMid,
      mid: mid,
    );
    hostMid = s.hostMid;
    currentMid = s.currentMid;
    if (s.reloadUp) {
      try {
        Get.find<DynamicsTabController>(
          tag: DynamicsTabType.up.name,
        ).onReload();
      } catch (_) {}
    }
    tabController.index = s.tabIndex;
    if (s.refreshPanel) {
      singleRefresh();
    }
    if (s.reloadTab) {
      controller?.onReload();
    }
  }

  Future<void> singleRefresh() {
    _cursor = read_api.dynUpCursorNew(showAll: _showAllUp);
    return super.onRefresh();
  }

  @override
  Future<void> onRefresh() {
    final controller = this.controller;
    if (controller != null) {
      singleRefresh();
      return controller.onRefresh();
    }
    return singleRefresh();
  }

  @override
  Future<void> showRefresh() {
    final controller = this.controller;
    if (controller != null) {
      singleRefresh();
      return controller.showRefresh();
    }
    return singleRefresh();
  }

  @override
  void animateToTop() {
    controller?.animateToTop();
    scrollController.animToTop();
  }

  @override
  void toTopOrRefresh() {
    final ctr = controller;
    if (ctr?.scrollController.hasClients == true) {
      if (ctr!.scrollController.position.pixels == 0) {
        if (scrollController.hasClients &&
            scrollController.position.pixels != 0) {
          scrollController.animToTop();
        }
        EasyThrottle.throttle(
          'topOrRefresh',
          const Duration(milliseconds: 500),
          showRefresh,
        );
      } else {
        animateToTop();
      }
    } else {
      super.toTopOrRefresh();
    }
  }

  @override
  void onClose() {
    tabController.dispose();
    super.onClose();
  }

  @override
  void onChangeAccount(bool isLogin) => onReload();

  @override
  Future<LoadingState<read_api.DynUpPanelData?>> customGetData() =>
      RustDynamic.upPanel(cursor: _cursor);

  @override
  Future<void> queryData([bool isRefresh = true]) {
    if (!isRefresh && _cursor.end) return Future.value();
    return super.queryData(isRefresh);
  }

  @override
  bool customHandleResponse(
    bool isRefresh,
    Success<read_api.DynUpPanelData?> response,
  ) {
    final data = response.response;
    // 已到底：Rust 没发请求。
    if (data == null) return true;
    _cursor = data.cursor;
    if (data.first) {
      loadingState.value = Success(
        UpPanelState(
          liveCount: data.liveCount ?? 0,
          liveUsers: data.liveUsers,
          upList: data.upList.toList(),
        ),
      );
    } else if (data.upList.isNotEmpty) {
      if (loadingState.value case Success(:final response)) {
        response.upList.addAll(data.upList);
        loadingState.refresh();
      }
    }
    return true;
  }
}
