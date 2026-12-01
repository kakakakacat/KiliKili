import 'package:kilikili/pages/msg_feed_top/unread_snapshot.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_msg.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';

class AtMeController extends CommonListController<AtFeed, AtFeedItem> {
  final unread = FeedUnreadSnapshot((counts) => counts.at);

  int? cursor;
  int? cursorTime;

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  List<AtFeedItem>? getDataList(AtFeed response) {
    if (response.cursor?.isEnd == true) {
      isEnd = true;
    }
    cursor = response.cursor?.id;
    cursorTime = response.cursor?.time;
    return response.items;
  }

  @override
  Future<void> onRefresh() {
    if (isLoading) return Future.value();
    unread.reset();
    cursor = null;
    cursorTime = null;
    return super.onRefresh();
  }

  @override
  Future<LoadingState<AtFeed>> customGetData() async {
    await unread.capture();
    final result = await RustMsg.msgFeedAtMe(
      cursor: cursor,
      cursorTime: cursorTime,
    );
    if (result case Success(:final response)) {
      unread.add(
        itemIds: response.items.map((item) => item.id).toList(),
        times: response.items.map((item) => item.atTime ?? 0).toList(),
      );
    }
    return result;
  }

  @pragma('vm:notify-debugger-on-exception')
  Future<void> onRemove(Object? id, int index) async {
    try {
      // tp=2 是「@我的」。
      final res = await RustMsg.delMsgfeed(2, '$id');
      if (res.isSuccess) {
        loadingState
          ..value.data!.removeAt(index)
          ..refresh();
        SmartDialog.showToast('删除成功');
      } else {
        res.toast();
      }
    } catch (_) {}
  }
}
