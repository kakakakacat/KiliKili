import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:kilikili/services/rust/rust_user.dart' show SubItem;
import 'package:kilikili/pages/common/page_order/page_order_mixin.dart';
import 'package:get/get.dart';

class SubDetailController
    extends CommonListController<FavSeasonDetail, FavSeasonMedia>
    with PageOrderMixin {
  late int id;
  String? heroTag;
  SubItem? subInfo;

  @override
  int get count => subInfo?.mediaCount ?? 0;

  @override
  int get ps => _ps;
  static const _ps = 20;

  @override
  void onInit() {
    super.onInit();
    final args = Get.arguments;
    id = args['id'];
    subInfo = args['subInfo'];
    heroTag = args['heroTag'];

    // 视频数不为 0 就倒序（从最后一页往前翻），判定在 Rust（#428）。
    if (RustFav.subDetailStartsDesc(subInfo?.mediaCount)) {
      updatePageOrderOnly(true);
      page = 1;
    }
    queryData();
  }

  @override
  List<FavSeasonMedia>? getDataList(FavSeasonDetail response) {
    // 列表页传进来的 info 与详情接口回的 info 是同一个形状，后者更新。
    subInfo = response.info ?? subInfo;
    return response.medias;
  }

  /// 倒序取到第 1 页、正序条数够了就到底；规则在 Rust（#428）。
  @override
  void checkIsEnd(int length) {
    if (RustFav.subDetailReachedEnd(
      pageDesc: pageDesc,
      page: page,
      loaded: length,
      mediaCount: subInfo?.mediaCount,
    )) {
      isEnd = true;
    }
  }

  @override
  Future<LoadingState<FavSeasonDetail>> customGetData() =>
      RustFav.favSeasonList(
        seasonId: id,
        ps: _ps,
        pn: page,
        pageDesc: pageDesc,
      );
}
