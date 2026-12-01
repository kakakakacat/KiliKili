import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_msg.dart';

/// feed 取数会推进服务端已读状态，必须先保存进入前的计数。
/// 标记保留到下次刷新 / 进入，表示「本次新消息」，不能随着服务端清零消失。
class FeedUnreadSnapshot {
  FeedUnreadSnapshot(this.countOf);

  final int Function(MsgFeedUnread) countOf;
  final ids = <int>{};
  bool _captured = false;
  int? _count;
  int _offset = 0;
  int? _lastViewAt;

  Future<void> capture() async {
    if (_captured) return;
    final result = await RustMsg.msgFeedUnread(
      const FeedBadgeSelection(reply: true, at: true, like: true, sysMsg: true),
    );
    if (result case Success(:final response)) {
      _count = countOf(response);
    }
    _captured = true;
  }

  void reset() {
    _captured = false;
    _count = null;
    _offset = 0;
    _lastViewAt = null;
    ids.clear();
  }

  void add({
    required List<int?> itemIds,
    required List<int> times,
    int? lastViewAt,
    bool latest = false,
  }) {
    if (_offset == 0) _lastViewAt = lastViewAt;
    final flags = RustMsg.feedUnreadFlags(
      times: times,
      lastViewAt: _lastViewAt,
      unreadCount: _count,
      offset: _offset,
      latest: latest,
    );
    for (var i = 0; i < flags.length; i++) {
      if (flags[i] && itemIds[i] != null) ids.add(itemIds[i]!);
    }
    _offset += itemIds.length;
  }
}
