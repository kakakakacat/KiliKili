import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_history.dart';
import 'package:kilikili/services/rust/rust_space.dart';
import 'package:kilikili/services/rust/rust_misc.dart' show FollowList, FollowUser;
import 'package:kilikili/utils/accounts.dart';
import 'package:get/get.dart';

abstract class FollowTypeController
    extends CommonListController<FollowList, FollowUser> {
  late final int mid;
  late final RxnString name;

  RxInt total = 0.obs;

  @override
  void onInit() {
    super.onInit();
    init();
  }

  void init() {
    final ownerMid = Accounts.main.mid;
    final Map? args = Get.arguments;
    mid = args?['mid'] ?? ownerMid;
    final String? name = args?['name'];
    this.name = RxnString(name);
    if (name == null) {
      queryUserName();
    }
    queryData();
  }

  Future<void> queryUserName() async {
    final res = await RustSpace.memberCard(mid: mid);
    name.value = res.dataOrNull?.name;
  }

  @override
  List<FollowUser>? getDataList(FollowList response) {
    total.value = response.total ?? 0;
    return response.list;
  }

  @override
  void checkIsEnd(int length) {
    if (RustHistory.reachedTotal(length, total.value)) {
      isEnd = true;
    }
  }
}
