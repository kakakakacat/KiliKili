import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_space.dart';
import 'package:get/get.dart';

class UpowerRankController
    extends CommonListController<UpowerRank, UpowerRankItem> {
  UpowerRankController({
    this.privilegeType,
    required this.upMid,
  });

  final int upMid;
  final int? privilegeType;

  late final Rx<List<UpowerLevel>?> tabs = Rx<List<UpowerLevel>?>(null);

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  List<UpowerRankItem>? getDataList(UpowerRank response) {
    isEnd = true;
    // 显示哪些档位标签由 Rust 判（`space_rank::upower_rank_tabs`）：只有不指定
    // 档位、且多于一个档位时非空。
    if (response.tabLevels.isNotEmpty) {
      tabs.value = response.tabLevels;
    }
    return response.items;
  }

  @override
  Future<LoadingState<UpowerRank>> customGetData() => RustSpace.upowerRank(
    upMid: upMid,
    page: page,
    privilegeType: privilegeType,
  );
}
