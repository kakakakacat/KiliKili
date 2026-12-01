import 'package:kilikili/common/constants.dart';
import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/init.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/accounts/account.dart';
import 'package:dio/dio.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';

/// 评论的**写操作**。只读部分（评论列表、楼中楼、评论区开关、表情包）已
/// 迁到 `lib/services/rust/rust_reply.dart`（S1 / issue #51）；点赞、点踩、
/// 置顶、举报与发评论随 #386 迁到 `lib/services/rust/rust_reply_write.dart`。
///
/// 剩下的 `replySubjectModify`（动态页 UP 主开关评论区）不在 #386 范围（Slint
/// 还没有动态页），随动态详情页迁 Slint 时一并迁走。
abstract final class ReplyHttp {
  /// 「刻意不带账号」的请求选项。评论这边已不再用它（匿名请求由 Rust 侧
  /// 按 ADR-011 自己构造上下文），保留是因为 `lib/http/dynamics.dart` 还在
  /// 用——它随 S5（#55）迁走时这里可以一并删掉。
  static final Options options = Options(
    headers: {...Constants.baseHeaders, 'cookie': ''},
    extra: {'account': const NoAccount()},
  );

  static Future<LoadingState<void>> replySubjectModify({
    required int oid,
    required int type,
    required int action,
  }) async {
    final res = await Request().post(
      Api.replySubjectModify,
      data: {
        'oid': oid,
        'type': type,
        'action': action,
        'csrf': Accounts.main.csrf,
      },
      options: Options(contentType: Headers.formUrlEncodedContentType),
    );
    if (res.data['code'] == 0) {
      if (res.data['data']?['action_toast'] case final String toast) {
        SmartDialog.showToast(toast);
      }
      return const Success(null);
    } else {
      SmartDialog.showToast(res.data['message'].toString());
      return const Error(null);
    }
  }
}
