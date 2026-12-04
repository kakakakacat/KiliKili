import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_live.dart';
import 'package:kilikili/pages/live_room/controller.dart';
import 'package:kilikili/services/rust/rust_live_write.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class LiveDmBlockController extends GetxController
    with GetSingleTickerProviderStateMixin {
  final roomId = Get.parameters['roomId']!;
  LiveRoomController? _controller;

  @override
  void onInit() {
    super.onInit();
    final args = Get.arguments;
    if (args is LiveRoomController) {
      _controller = args;
    }
    tabController = TabController(length: 2, vsync: this);
    queryData();
  }

  late final TabController tabController;

  bool _isLoaded = false;
  final RxList<String> keywordList = <String>[].obs;
  final RxList<LiveShieldUser> shieldUserList = <LiveShieldUser>[].obs;

  Future<void> queryData() async {
    final res = await RustLive.shieldInfo(roomId: int.parse(roomId));
    if (res case Success(:final response)) {
      _isLoaded = true;
      // 未登录或没有任何屏蔽设置时 Rust 给两个空列表而不是 null——
      // 基线那边是 `ShieldInfo?` 为 null，调用点同样当空处理。
      keywordList.addAll(response.keywords);
      shieldUserList.addAll(response.shieldUsers);
    } else {
      res.toast();
    }
  }

  void _updateLiveRoomRules() {
    if (_isLoaded && _controller != null) {
      _controller!.updateBlockRules(
        keywordList.rawValue,
        shieldUserList.map((e) => e.uid).toSet(),
      );
    }
    _controller = null;
  }

  Future<void> addShieldKeyword(bool isKeyword, String value) async {
    if (isKeyword) {
      final res = await RustLiveWrite.addShieldKeyword(value);
      if (res.isSuccess) {
        keywordList.insert(0, value);
      } else {
        res.toast();
      }
    } else {
      final res = await RustLiveWrite.shieldUser(
        uid: value,
        roomId: int.parse(roomId),
      );
      if (res case Success(:final response)) {
        shieldUserList.insert(0, response);
      } else {
        res.toast();
      }
    }
  }

  Future<void> onRemove(int index, Object item) async {
    assert(item is LiveShieldUser || item is String);
    if (item is LiveShieldUser) {
      final res = await RustLiveWrite.unshieldUser(
        uid: item.uid,
        roomId: int.parse(roomId),
      );
      if (res.isSuccess) {
        shieldUserList.removeAt(index);
      } else {
        res.toast();
      }
    } else {
      final res = await RustLiveWrite.delShieldKeyword(item as String);
      if (res.isSuccess) {
        keywordList.removeAt(index);
      } else {
        res.toast();
      }
    }
  }

  @override
  void onClose() {
    _updateLiveRoomRules();
    tabController.dispose();
    super.onClose();
  }
}
