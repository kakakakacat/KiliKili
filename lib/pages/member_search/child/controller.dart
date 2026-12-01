import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/member/search_type.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/pages/member_search/controller.dart';
import 'package:kilikili/rust/api/dyn_feed.dart' as feed_api;
import 'package:kilikili/services/rust/dyn_feed_compat.dart';
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:kilikili/services/rust/rust_space.dart' as rust;
import 'package:kilikili/utils/storage_pref.dart';

class MemberSearchChildController extends CommonListController {
  MemberSearchChildController(this.controller, this.searchType);

  final MemberSearchController controller;
  final MemberSearchType searchType;

  // archive
  static const _ps = 20;
  late final _mid = int.parse(controller.mid);

  // dynamic
  String? offset;

  /// 到底判定在 Rust（`space_rules::space_search_is_end`）。`-1` 是还没取过。
  @override
  void checkIsEnd(int length) {
    final count = controller.counts[searchType.index];
    if (count != -1 && rust.spaceSearchIsEnd(total: count, loaded: length)) {
      isEnd = true;
    }
  }

  @override
  List? getDataList(response) {
    switch (searchType) {
      case MemberSearchType.archive:
        final rust.SpaceSearchArchivePage data = response;
        controller.counts[searchType.index] = data.total?.toInt() ?? 0;
        return data.items;
      case MemberSearchType.dynamic:
        final feed_api.DynFeedData data = response;
        offset = data.offset;
        if (data.hasMore == false) {
          isEnd = true;
        }
        controller.counts[searchType.index] = data.total ?? 0;
        // 基线：服务端没给 items 时为 null。
        return data.items.isEmpty ? null : data.toItemModels();
    }
  }

  @override
  Future<void> onRefresh() {
    offset = null;
    return super.onRefresh();
  }

  @override
  Future<LoadingState> customGetData() {
    return switch (searchType) {
      MemberSearchType.archive => rust.RustSpace.searchArchiveGrpc(
        mid: _mid,
        page: page,
        pageSize: _ps,
        keyword: controller.editingController.text,
      ),
      // 请求与屏蔽词 / 带货过滤在 Rust（#486），设置同关注动态流。
      MemberSearchType.dynamic => RustDynamic.spaceDynamicSearch(
        mid: _mid,
        page: page,
        offset: offset ?? '',
        keyword: controller.editingController.text,
        banWord: Pref.banWordForDyn,
        antiGoods: Pref.antiGoodsDyn,
      ),
    };
  }
}
