import 'dart:async';

import 'package:kilikili/pages/common/common_controller.dart';
import 'package:kilikili/pages/rank/zone/controller.dart';
import 'package:kilikili/services/rust/rust_rank_zone.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class RankController extends GetxController
    with GetSingleTickerProviderStateMixin, ScrollOrRefreshMixin {
  RxInt tabIndex = 0.obs;
  late TabController tabController;

  ZoneController get controller {
    final item = RustRankZone.all[tabController.index];
    return Get.find<ZoneController>(tag: ZoneController.tagOf(item));
  }

  @override
  ScrollController get scrollController => controller.scrollController;

  @override
  void onInit() {
    super.onInit();
    tabController = TabController(length: RustRankZone.all.length, vsync: this);
  }

  @override
  void onClose() {
    tabController.dispose();
    super.onClose();
  }

  @override
  Future<void> onRefresh() => controller.onRefresh();

  @override
  Future<void> showRefresh() => controller.showRefresh();
}
