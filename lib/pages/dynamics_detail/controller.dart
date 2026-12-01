import 'dart:async';

import 'package:kilikili/rust/api/dyn_menu.dart' as dyn_menu_api;
import 'package:kilikili/common/widgets/scroll_physics.dart' show ReloadMixin;
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/models_new/dynamic/dyn_mention/item.dart';
import 'package:kilikili/pages/common/dyn/common_dyn_controller.dart';
import 'package:kilikili/pages/common/reply/reply_controller.dart';
import 'package:kilikili/services/rust/rust_dyn_publish.dart';
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:kilikili/utils/id_utils.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:kilikili/services/rust/dyn_feed_compat.dart';

class DynamicDetailController extends CommonDynController
    with
        ReloadMixin,
        GetSingleTickerProviderStateMixin,
        ReplyLocateMixin,
        MainReplyLocateMixin,
        DynReplyLocateMixin {
  DynamicDetailController({super.count});

  @override
  late int oid;
  @override
  late int replyType;
  late DynamicItemModel dynItem;
  @override
  MentionItem? get mentionItem => dynItem.modules.moduleAuthor?.mentionItem;

  @override
  dynamic get sourceId => replyType == 1 ? IdUtils.av2bv(oid) : oid;

  @override
  void onInit() {
    super.onInit();
    dynItem = args['item'];
    final commentType = dynItem.basic?.commentType;
    final commentIdStr = dynItem.basic?.commentIdStr;
    if (commentType != null &&
        commentType != 0 &&
        commentIdStr != null &&
        commentIdStr.isNotEmpty) {
      _init(commentIdStr, commentType);
    } else {
      RustDynamic.detail(id: dynItem.idStr).then((res) {
        if (res case Success(:final response)) {
          final basic = response.toItemModel().basic;
          _init(basic!.commentIdStr!, basic.commentType!);
        } else {
          res.toast();
        }
      });
    }
  }

  void _init(String commentIdStr, int commentType) {
    oid = int.parse(commentIdStr);
    replyType = commentType;
    queryData();
  }

  Future<LoadingState> onSetPubSetting(bool isPrivate, Object dynId) async {
    // action 与成功后的标记由 Rust 定（`dyn_menu::pub_setting`）。
    final setting = dyn_menu_api.dynPubSetting(
      badgeText: isPrivate ? dyn_menu_api.dynPrivateBadge() : null,
    );
    final res = await RustDynamic.privatePubSetting(
      dynamicId: dynId,
      action: setting.action,
    );
    if (res.errorKind == null) {
      dynItem.modules.moduleAuthor?.badgeText = setting.badgeAfter;
      SmartDialog.showToast('设置成功');
    } else {
      SmartDialog.showToast(res.errorDetail ?? '设置失败');
    }
    return res.errorKind == null
        ? const Success(null)
        : Error(res.errorDetail ?? '设置失败');
  }

  Future<void> onSetReplySubject(int action) async {
    final res = await RustDynPublish.replySubjectModify(
      oid: oid,
      type: replyType,
      action: action,
    );
    switch (res) {
      case Success(:final response):
        if (response != null) SmartDialog.showToast(response);
        Timer(const Duration(milliseconds: 500), () {
          if (!isClosed) {
            onReload();
          }
        });
      case Error(:final errMsg):
        SmartDialog.showToast(errMsg.toString());
      default:
    }
  }

  @override
  Future<void> onReload() {
    reload = true;
    return super.onReload();
  }
}
