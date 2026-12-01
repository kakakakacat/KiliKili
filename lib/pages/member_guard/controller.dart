import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_space.dart';
import 'package:get/get_core/src/get_main.dart';
import 'package:get/get_navigation/get_navigation.dart';

class MemberGuardController
    extends CommonListController<MemberGuardPage, GuardItem> {
  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  final int ruid = Get.arguments['ruid'];

  late List<GuardItem> tops;

  @override
  List<GuardItem>? getDataList(MemberGuardPage response) {
    return response.items;
  }

  /// 到底与前三名都由 Rust 判（`bili_domain::space_rank`）：第一页的前三名
  /// 已从 `items` 挪进 `tops`。
  @override
  bool customHandleResponse(bool isRefresh, Success<MemberGuardPage> response) {
    if (response.response.isEnd) {
      isEnd = true;
    }
    if (isRefresh) {
      tops = response.response.tops;
    }
    return false;
  }

  @override
  Future<LoadingState<MemberGuardPage>> customGetData() =>
      RustSpace.memberGuard(ruid: ruid, page: page);
}
