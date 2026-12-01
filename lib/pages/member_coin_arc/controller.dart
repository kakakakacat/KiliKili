import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_space.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';

/// 最近投币 / 最近点赞的全量列表。两条接口只换路径，一个控制器按 [coin] 选。
class MemberCoinLikeArcController
    extends CommonListController<CoinLikeArcPage, CoinLikeArcItem> {
  final bool coin;
  final int mid;
  MemberCoinLikeArcController({required this.coin, required this.mid});

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  List<CoinLikeArcItem>? getDataList(CoinLikeArcPage response) {
    return response.items;
  }

  @override
  Future<LoadingState<CoinLikeArcPage>> customGetData() =>
      RustSpace.coinLikeArc(coin: coin, mid: mid, page: page);
}
