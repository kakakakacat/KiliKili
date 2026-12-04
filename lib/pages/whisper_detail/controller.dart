import 'dart:async';

import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_im.dart';
import 'package:kilikili/services/rust/rust_msg.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/extension/scroll_controller_ext.dart';
import 'package:kilikili/utils/feed_back.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class WhisperDetailController
    extends CommonListController<ImMessagePage, ImMessage> {
  late final account = Accounts.main;

  late final int talkerId;
  late final String name;
  late final String? face;
  late final int? mid;
  late final bool isLive;

  int? msgSeqno;

  @override
  void onInit() {
    super.onInit();
    final args = Get.arguments;
    talkerId = args['talkerId'];
    name = args['name'];
    face = args['face'];
    mid = args['mid'];
    isLive = args['isLive'] ?? false;
    queryData();
  }

  @override
  bool customHandleResponse(bool isRefresh, Success<ImMessagePage> response) {
    final msgs = response.response.messages;
    if (msgs.isNotEmpty) {
      msgSeqno = msgs.last.msgSeqno;
      msgs.removeWhere((e) => e.kind == ImMsgKind.drawBack);
    }
    return false;
  }

  /// 消息标记已读。位点由 Rust 从最新消息计算，与向前翻页的游标分开。
  Future<void> ackSessionMsg(int ackSeqno) async {
    final res = await RustMsg.ackSessionMsg(
      talkerId: talkerId,
      ackSeqno: ackSeqno,
    );
    if (!res.isSuccess) {
      res.toast();
    }
  }

  late bool _isSending = false;

  /// 发一条私信。
  ///
  /// **这条一次都不会自动重发**（Rust 侧定级 `Unsafe`）。`devId` 由
  /// `RustIm.sendMessage` 在这一次调用内生成一次——服务端拿它去重，
  /// 每次重新生成等于告诉服务端「这是新的一条」。
  ///
  /// [picContent] 是 [RustIm.pictureContent] 组好的图片内容；`content`
  /// 的 JSON 组装都在 Rust（issue #550）。
  Future<void> sendMsg({
    String? message,
    String? picContent,
    required VoidCallback onClearText,
    ImMsgKind? kind,
    int? index,
  }) async {
    assert((message != null) ^ (picContent != null));
    if (_isSending) return;
    _isSending = true;
    feedBack();
    SmartDialog.dismiss();
    if (!account.isLogin) {
      SmartDialog.showToast('请先登录');
      _isSending = false;
      return;
    }
    final isDrawBack = kind == ImMsgKind.drawBack;
    final msgKind =
        kind ?? (picContent != null ? ImMsgKind.picture : ImMsgKind.text);
    final msgType = RustIm.msgTypeOf(msgKind);
    if (msgType == null) {
      SmartDialog.showToast('不支持发送这种消息');
      _isSending = false;
      return;
    }
    final res = await RustIm.sendMessage(
      senderUid: account.mid,
      receiverId: mid!,
      msgType: msgType,
      content: isDrawBack
          ? RustIm.drawBackContent(loadingState.value.data![index!].msgKey)
          : picContent ?? RustIm.textContent(message!),
    );
    SmartDialog.dismiss();
    if (res.isSuccess) {
      if (isDrawBack) {
        // 撤回成功：换掉列表里那一条（FRB 导出的类型不可变）。
        final list = loadingState.value.data!;
        final item = list[index!];
        list[index] = ImMessage(
          senderUid: item.senderUid,
          receiverId: item.receiverId,
          msgType: item.msgType,
          kind: item.kind,
          msgSource: item.msgSource,
          msgStatus: 1,
          msgKey: item.msgKey,
          msgSeqno: item.msgSeqno,
          timestamp: item.timestamp,
          content: item.content,
          body: item.body,
        );
        loadingState.refresh();
        SmartDialog.showToast('撤回成功');
      } else {
        onRefresh();
        onClearText();
        SmartDialog.showToast('发送成功');
      }
    } else {
      res.toast();
    }
    _isSending = false;
  }

  @override
  List<ImMessage>? getDataList(ImMessagePage response) {
    if (!response.hasMore) {
      isEnd = true;
    }
    return response.messages;
  }

  @override
  Future<void> onRefresh() {
    msgSeqno = null;
    scrollController.jumpToTop();
    return super.onRefresh();
  }

  @override
  Future<LoadingState<ImMessagePage>> customGetData() async {
    final result = await RustIm.messages(
      talkerId: talkerId,
      endSeqno: msgSeqno,
    );
    if (result case Success(:final response)) {
      if (msgSeqno == null && response.readSeqno != null) {
        final seqno = response.readSeqno!;
        await ackSessionMsg(seqno);
      }
    }
    return result;
  }

  Future<LoadingState> onReport(
    ImMessage item,
    int reasonType,
    String reasonDesc,
  ) {
    return RustMsg.imMsgReport(
      accusedUid: item.senderUid,
      reasonType: reasonType,
      reasonDesc: reasonDesc,
      comment: {'group_id': 0, 'msg_key': '${item.msgKey}'},
      extra: {"msg_keys": []},
    );
  }
}
