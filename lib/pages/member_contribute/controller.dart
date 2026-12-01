import 'dart:math';

import 'package:kilikili/services/rust/rust_space.dart';
import 'package:kilikili/pages/member/controller.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class MemberContributeCtr extends GetxController
    with GetSingleTickerProviderStateMixin {
  MemberContributeCtr({
    required this.heroTag,
    required this.initialIndex,
  });
  final String? heroTag;
  final int? initialIndex;

  TabController? tabController;
  List<Tab>? tabs;
  late final _ctr = Get.find<MemberController>(tag: heroTag);
  List<SpaceTab2Item>? items;

  @override
  void onInit() {
    super.onInit();
    SpaceTab2 contribute = _ctr.tab2!.firstWhere(
      (item) => item.param == 'contribute',
    );
    // 要不要补「全部合集/列表」由 Rust 定（#457）；返回新列表，不改
    // `tab2` 里那一份，投稿页重建也不会重复追加。
    final items = spaceContributeItems(
      items: contribute.items,
      hasSeasonOrSeries: _ctr.hasSeasonOrSeries == true,
    );
    if (items.isNotEmpty) {
      this.items = items;
      if (items.length > 1) {
        tabs = items.map((item) => Tab(text: item.title)).toList();
        tabController = TabController(
          vsync: this,
          length: items.length,
          initialIndex: max(0, initialIndex ?? 0),
        );
      }
    }
  }

  @override
  void onClose() {
    tabController?.dispose();
    super.onClose();
  }
}
