import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/home_tab_type.dart';
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:kilikili/pages/common/common_controller.dart'
    show RefreshImplMixin;
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/account_service.dart';
import 'package:kilikili/utils/extension/scroll_controller_ext.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:kilikili/services/rust/rust_pgc.dart';
import 'package:flutter/widgets.dart' show ScrollController;
import 'package:get/get.dart';

class PgcController
    extends CommonListController<List<PgcIndexItem>?, PgcIndexItem>
    with AccountMixin, RefreshImplMixin {
  PgcController({required this.tabType})
    : tabInfo = RustPgc.tabInfo(
        tabType == HomeTabType.cinema ? PgcHomeTab.cinema : PgcHomeTab.bangumi,
      );

  final HomeTabType tabType;

  /// 按标签分的协议取值（`indexType`、追番列表的 `type`、有没有时间表），
  /// 表在 `bili_domain::pgc_home`（#343）。
  final PgcHomeTabInfo tabInfo;

  late final showPgcTimeline = tabInfo.hasTimeline && Pref.showPgcTimeline;

  @override
  final accountService = Get.find<AccountService>();

  @override
  void onInit() {
    super.onInit();

    queryData();
    queryPgcFollow();
    if (showPgcTimeline) {
      queryPgcTimeline();
    }
  }

  @override
  Future<void> onRefresh() {
    if (accountService.isLogin.value) {
      _refreshPgcFollow();
    }
    if (showPgcTimeline) {
      queryPgcTimeline();
    }
    return super.onRefresh();
  }

  void _refreshPgcFollow() {
    followPage = 1;
    followEnd = false;
    queryPgcFollow();
  }

  // follow
  late int followPage = 1;
  late RxInt followCount = (-1).obs;
  late bool followLoading = false;
  late bool followEnd = false;
  late Rx<LoadingState<List<FavPgcItem>?>> followState =
      LoadingState<List<FavPgcItem>?>.loading().obs;
  final followController = ScrollController();

  // timeline
  late Rx<LoadingState<List<TimelineDay>?>> timelineState =
      LoadingState<List<TimelineDay>?>.loading().obs;

  /// 番剧、国创两条时间表的取数与按天合并都在 Rust
  /// （`bili_api::pgc::fetch_home_timeline`，#343）。
  Future<void> queryPgcTimeline() async {
    timelineState.value = await RustPgc.homeTimeline();
  }

  // 我的订阅
  Future<void> queryPgcFollow([bool isRefresh = true]) async {
    if (!accountService.isLogin.value ||
        followLoading ||
        (!isRefresh && followEnd)) {
      return;
    }
    followLoading = true;
    final res = await RustFav.favPgc(
      type: tabInfo.followType,
      pn: followPage,
    );

    if (res case Success(:final response)) {
      final list = response.list;
      followCount.value = response.total ?? -1;

      if (list.isEmpty) {
        followEnd = true;
        if (isRefresh) {
          followState.value = const Success(null);
        }
        followLoading = false;
        return;
      }

      if (isRefresh) {
        if (list.length >= followCount.value) {
          followEnd = true;
        }
        followState.value = Success(list);
        followController.jumpToTop();
      } else if (followState.value case Success(:final response)) {
        final currentList = response!..addAll(list);
        if (currentList.length >= followCount.value) {
          followEnd = true;
        }
        followState.refresh();
      }
      followPage++;
    } else if (isRefresh) {
      followState.value = res as Error;
    }
    followLoading = false;
  }

  @override
  Future<LoadingState<List<PgcIndexItem>?>> customGetData() => RustPgc.index(
    page: page,
    indexType: tabInfo.indexType,
  );

  @override
  void onClose() {
    followController.dispose();
    super.onClose();
  }

  @override
  void onChangeAccount(bool isLogin) {
    if (isLogin) {
      _refreshPgcFollow();
    } else {
      followState.value = LoadingState.loading();
    }
  }
}
