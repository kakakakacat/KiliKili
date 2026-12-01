import 'package:kilikili/services/rust/rust_space.dart';

import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/pages/member/controller.dart';
import 'package:collection/collection.dart';
import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:get/get.dart';

class MemberOpusController
    extends CommonListController<SpaceOpusFlowPage, SpaceOpusFlowItem> {
  MemberOpusController({
    required this.heroTag,
    required this.mid,
  });

  final String? heroTag;
  final int mid;

  String? next;

  /// 当前选中的筛选项。服务端不下发筛选条时就用 Rust 给的兜底项。
  ///
  /// 比较只看 `meta`（见 [isSelected]）：FRB 生成的 `==` 三个字段都比，
  /// 不能直接用。兜底项与选中判定都在 `bili_domain::space_rules`（#457）。
  Rx<SpaceTabFilter> type = spaceOpusDefaultFilter().obs;

  bool isSelected(SpaceTabFilter filter) =>
      spaceTabFilterSame(a: filter, b: type.value);
  List<SpaceTabFilter>? filter;
  SpaceOpusCollectionSection? collection;

  @override
  void onInit() {
    super.onInit();
    filter = Get.find<MemberController>(tag: heroTag).tab2
        ?.firstWhereOrNull((e) => e.param == 'contribute')
        ?.items
        .firstWhereOrNull((e) => e.param == 'opus')
        ?.filters;
    queryData();
  }

  @override
  Future<void> onRefresh() {
    next = null;
    collection = null;
    return super.onRefresh();
  }

  @override
  List<SpaceOpusFlowItem>? getDataList(SpaceOpusFlowPage response) {
    final next = response.next;
    if (next != null) {
      this.next = next;
    } else {
      isEnd = true;
    }
    return response.items;
  }

  @override
  bool customHandleResponse(
    bool isRefresh,
    Success<SpaceOpusFlowPage> response,
  ) {
    if (isRefresh && response.response.collection != null) {
      collection = response.response.collection;
    }
    return super.customHandleResponse(isRefresh, response);
  }

  @override
  Future<LoadingState<SpaceOpusFlowPage>> customGetData() => RustSpace.opusFlow(
    hostMid: mid,
    next: next,
    filterType: type.value.meta,
  );

  void onCollapseCollection() {
    try {
      final outerController = Get.find<MemberController>(tag: heroTag)
          .scrollKey
          .currentState!
          .outerController;
      outerController.jumpTo(outerController.offset);
    } catch (_) {
      if (kDebugMode) rethrow;
    }
  }
}
