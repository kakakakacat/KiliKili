import 'package:kilikili/common/widgets/flutter/refresh_indicator.dart'
    show RefreshIndicatorState;
import 'package:kilikili/common/widgets/scroll_physics.dart' show ReloadMixin;
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/http/search.dart';
import 'package:kilikili/models/common/member/archive_order_type_app.dart';
import 'package:kilikili/models/common/member/archive_sort_type_app.dart';
import 'package:kilikili/models/common/member/contribute_type.dart';
import 'package:kilikili/models/common/video/source_type.dart';
import 'package:kilikili/models_new/space/space_archive/item.dart';
import 'package:kilikili/services/rust/rust_space.dart' as rust;
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/pages/member/controller.dart';
import 'package:kilikili/utils/extension/dimension_ext.dart';
import 'package:kilikili/utils/id_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:flutter/widgets.dart' show GlobalKey;
import 'package:get/get.dart';

class MemberVideoCtr
    extends CommonListController<rust.SpaceArchivePage, SpaceArchiveItem>
    with ReloadMixin {
  MemberVideoCtr({
    required this.heroTag,
    required this.type,
    required this.mid,
    required this.seasonId,
    required this.seriesId,
    this.username,
    this.title,
  }) : isVideo = type == .video;

  final String? heroTag;
  final ContributeType type;
  final bool isVideo;
  int? seasonId;
  int? seriesId;
  final int mid;
  late ArchiveOrderTypeApp order = .pubdate;
  late ArchiveSortTypeApp sort = .desc;
  int? count;
  int? next;
  rust.SpaceEpisodicButton? episodicButton;
  final String? username;
  final String? title;

  String? firstAid;
  String? lastAid;
  String? fromViewAid;
  final RxBool _isLocating = false.obs;
  bool get isLocating => _isLocating.value;
  void setIsLocating(bool value, {bool isOnlyInnerScroll = true}) {
    _isLocating.value = value;
    if (isOnlyInnerScroll) {
      onlyInnerScroll = value;
    }
  }

  set onlyInnerScroll(bool value) {
    final state = Get.find<MemberController>(tag: heroTag)
        .scrollKey
        .currentState;
    if (state != null && state.mounted) {
      state.onlyInnerScroll = value;
    }
  }

  bool isLoadPrevious = false;
  bool? hasPrev;

  @override
  GlobalKey<RefreshIndicatorState>? refreshKey;

  @override
  Future<void> onRefresh() {
    isLoadPrevious = false;
    firstAid = null;
    lastAid = null;
    next = null;
    isEnd = false;
    page = 0;
    return queryData();
  }

  @override
  void onInit() {
    super.onInit();
    if (isVideo) {
      fromViewAid = Get.parameters['from_view_aid'];
      if (fromViewAid?.isNotEmpty ?? false) {
        refreshKey = GlobalKey();
      }
    }
    page = 0;
    queryData();
  }

  @override
  bool customHandleResponse(
    bool isRefresh,
    Success<rust.SpaceArchivePage> response,
  ) {
    final data = response.response;
    episodicButton = data.episodicButton;
    next = data.next?.toInt();
    // Rust 的结构不可变，拼接落在这个本地列表上。
    final items = data.items.map(SpaceArchiveItem.fromRust).toList();
    // 前翻 / 到底 / 条数的判定在 `bili_domain::space_rules`（#457）。
    final outcome = rust.spaceArchiveOutcome(
      kind: type.kind,
      firstPage: page == 0,
      loadPrevious: isLoadPrevious,
      hasNext: data.hasNext,
      hasPrev: data.hasPrev,
      next: data.next,
      itemCount: items.length,
      count: data.count,
    );
    if (outcome.hasPrev case final hasPrev?) {
      this.hasPrev = hasPrev;
    }
    if (outcome.releaseInnerScroll) {
      onlyInnerScroll = false;
    }
    if (outcome.reachedEnd) {
      isEnd = true;
    }
    count = outcome.count?.toInt();
    if (page != 0) {
      if (loadingState.value case Success(:final response)) {
        if (isLoadPrevious) {
          items.addAll(response!);
        } else {
          items.insertAll(0, response!);
        }
      }
    }
    firstAid = items.firstOrNull?.param;
    lastAid = items.lastOrNull?.param;
    isLoadPrevious = false;
    loadingState.value = Success(items);
    return true;
  }

  @override
  Future<LoadingState<rust.SpaceArchivePage>> customGetData() {
    // 游标、排序与页码哪些要发，由 Rust 定（#457）。
    final query = rust.spaceArchiveQuery(
      kind: type.kind,
      loadPrevious: isLoadPrevious,
      locating: isLocating,
      page: page,
      firstAid: firstAid,
      lastAid: lastAid,
      order: order.kind,
      sort: sort.kind,
    );
    return rust.RustSpace.spaceArchive(
      kind: type.kind,
      mid: mid,
      aid: query.aid,
      order: query.order,
      sort: query.sort,
      page: query.page?.toInt(),
      next: next,
      seasonId: seasonId,
      seriesId: seriesId,
      includeCursor: query.includeCursor,
    );
  }

  void queryBySort() {
    if (isLoading) return;
    if (isVideo) {
      setIsLocating(false);
      order = order == .pubdate ? .click : .pubdate;
    } else {
      sort = sort == .desc ? .asc : .desc;
    }
    onReload();
  }

  Future<void> toViewPlayAll() async {
    final episodicButton = this.episodicButton!;
    final items = loadingState.value.dataOrNull ?? const <SpaceArchiveItem>[];
    // 走「继续播放」还是「播放全部」、带哪些参数，由 Rust 定（#457）。
    final plan = rust.spacePlayAll(
      kind: type.kind,
      buttonText: episodicButton.text,
      buttonUri: episodicButton.uri,
      mid: mid,
      seasonId: seasonId,
      seriesId: seriesId,
      order: order.kind,
      sort: sort.kind,
      count: count,
      itemsWithCid: items.map((e) => e.cid != null).toList(),
    );
    if (plan == null) return;
    final favTitle = '$username: ${title ?? episodicButton.text ?? '播放全部'}';

    if (plan.isContinue) {
      final aid = plan.oid!.toInt();
      final oid = aid.toString();
      final bvid = IdUtils.av2bv(aid);
      final res = await SearchHttp.ab2cWithDimension(aid: oid, bvid: bvid);
      final cid = res?.cid;
      if (cid != null) {
        PageUtils.toVideoPage(
          aid: aid,
          bvid: bvid,
          cid: cid,
          dimension: res!.dimension,
          extraArguments: {
            'sourceType': SourceType.archive,
            'mediaId': plan.mediaId.toInt(),
            'oid': oid,
            'favTitle': favTitle,
            'count': ?plan.count?.toInt(),
            'mediaType': ?plan.mediaType?.toInt(),
            'desc': plan.desc,
            'sortField': ?plan.sortField?.toInt(),
            'isContinuePlaying': true,
          },
        );
      }
      return;
    }

    final element = items[plan.index!.toInt()];
    bool isVertical = false;
    if (element.uri case final uri?) {
      isVertical = uri.isVerticalFromUri;
    }
    PageUtils.toVideoPage(
      bvid: element.bvid,
      cid: element.cid!,
      cover: element.cover,
      title: element.title,
      isVertical: isVertical,
      extraArguments: {
        'sourceType': SourceType.archive,
        'mediaId': plan.mediaId.toInt(),
        'oid': IdUtils.bv2av(element.bvid!),
        'favTitle': favTitle,
        'count': ?plan.count?.toInt(),
        'mediaType': ?plan.mediaType?.toInt(),
        'desc': plan.desc,
        'sortField': ?plan.sortField?.toInt(),
      },
    );
  }

  @override
  Future<void> onReload() {
    reload = true;
    setIsLocating(false);
    return super.onReload();
  }
}
