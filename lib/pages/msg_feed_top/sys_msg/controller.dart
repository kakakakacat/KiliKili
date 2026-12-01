import 'package:kilikili/pages/msg_feed_top/unread_snapshot.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_msg.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';

class SysMsgController
    extends CommonListController<List<SysMsgItem>, SysMsgItem> {
  final unread = FeedUnreadSnapshot((counts) => counts.sysMsg);

  int? cursor;

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  void handleListResponse(List<SysMsgItem> dataList) {
    cursor = dataList.last.cursor;
  }

  @override
  Future<void> onRefresh() {
    if (isLoading) return Future.value();
    unread.reset();
    cursor = null;
    return super.onRefresh();
  }

  Future<void> onRemove(Object? id, int index) async {
    try {
      final res = await RustMsg.delSysMsg('$id');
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

  @override
  Future<LoadingState<List<SysMsgItem>>> customGetData() async {
    await unread.capture();
    final result = await RustMsg.msgFeedNotify(cursor: cursor);
    if (result case Success(:final response)) {
      if (cursor == null && response.isNotEmpty) {
        final nextCursor = response.first.cursor;
        if (nextCursor != null) {
          final ack = await RustMsg.msgSysUpdateCursor(nextCursor);
          if (!ack.isSuccess) ack.toast();
        }
      }
      unread.add(
        itemIds: response.map((item) => item.id).toList(),
        times: List.filled(response.length, 0),
      );
    }
    return result;
  }
}
