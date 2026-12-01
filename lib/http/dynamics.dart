import 'package:kilikili/common/constants.dart';
import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/init.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models_new/dynamic/dyn_mention/data.dart';
import 'package:kilikili/models_new/dynamic/dyn_mention/group.dart';
import 'package:kilikili/models_new/dynamic/dyn_topic_feed/topic_card_list.dart';

/// 动态域剩下还在 Dart 的接口。**S5 续单（#150）图片切片之后还剩 7 条。**
///
/// 已迁到 Rust（见 `lib/services/rust/rust_dynamic.dart`）：专栏信息、文集、
/// 话题顶部、推荐话题、部落气泡，以及发布页的话题搜索（那条原在
/// `lib/http/search.dart`，因为是 `TopicItem` 的第二个生产者而一并迁走）。
/// 对应的 `lib/models_new/{bubble,article/article_info,article/article_list,
/// dynamic/dyn_topic_top,dynamic/dyn_topic_pub_search}` 已在同一个 PR 里
/// 删除（ADR-011 决策四）。`dynReaction` 全仓库零调用点，直接删掉。
/// 关注动态流 `followDynamic` 随 #485、动态详情 `dynamicDetail` 与 UP 主横条
/// `followUp` / `dynUpList` / `followings` 随 #486 迁到 Rust（卡片模型在
/// `bili_domain::dyn_card`，横条规则在 `bili_domain::dyn_up`），
/// `lib/models/dynamics/up.dart` 与 `follow_compat.dart` 一并删除。
///
/// 剩下这些留在 Dart 是**刻意的**，分两类，别顺手一起迁：
///
/// 1. **经过枢纽模型的**——`topicFeed`、`topicFold`。它们产出
///    `lib/models/dynamics/result.dart` 里的 `DynamicItemModel`（多态卡片树），
///    随 #488。图文 / 专栏详情 `opusDetail` / `articleView` 已随 #487 迁到
///    Rust（`RustDynamic.opusDetail/articleView`，正文块在
///    `bili_domain::article`）。
/// 2. **各有一处独立障碍的**：
///    - `dynMention`：`MentionItem with MultiSelectData` 掺着 widget 层的
///      多选 mixin，要连同选择页一起改；
///
/// 发布与编辑 `createDynamic` / `editDyn` 随 #489 迁到 Rust
/// （`lib/services/rust/rust_dyn_publish.dart`）。
///
/// 去向都在 **issue #150**，迁完之后这个文件整个删掉。
abstract final class DynamicsHttp {
  // 动态点赞
  // static Future likeDynamic({
  //   required String? dynamicId,
  //   required int? up,
  // }) async {
  //   final res = await Request().post(
  //     Api.likeDynamic,
  //     queryParameters: {
  //       'dynamic_id': dynamicId,
  //       'up': up,
  //       'csrf': Accounts.main.csrf,
  //     },
  //   );
  //   if (res.data['code'] == 0) {
  //     return {
  //       'status': true,
  //       'data': res.data['data'],
  //     };
  //   } else {
  //     return {'status': false, 'msg': res.data['message']};
  //   }
  // }

  static Future<LoadingState<TopicCardList?>> topicFeed({
    required Object topicId,
    String? offset,
    required int sortBy,
  }) async {
    final res = await Request().get(
      Api.topicFeed,
      queryParameters: {
        'topic_id': topicId,
        'sort_by': sortBy,
        'offset': ?offset,
        'page_size': 20,
        'source': 'Web',
        'features': Constants.dynFeatures,
      },
    );
    if (res.data['code'] == 0) {
      final list = res.data['data']?['topic_card_list'];
      if (list == null) {
        return const Success(null);
      } else {
        return Success(TopicCardList.fromJson(list));
      }
    } else {
      return Error(res.data['message']);
    }
  }

  static Future<LoadingState<TopicCardList?>> topicFold({
    required Object topicId,
    required int sortBy,
  }) async {
    final res = await Request().get(
      Api.topicFold,
      queryParameters: {
        'topic_id': topicId,
        'sort_by': sortBy,
      },
    );
    if (res.data['code'] == 0) {
      final list = res.data['data']?['topic_card_list'];
      if (list == null) {
        return const Success(null);
      } else {
        return Success(TopicCardList.fromJson(list));
      }
    } else {
      return Error(res.data['message']);
    }
  }

  static Future<LoadingState<List<MentionGroup>?>> dynMention({
    String? keyword,
  }) async {
    final res = await Request().get(
      Api.dynMention,
      queryParameters: {
        if (keyword != null && keyword.isNotEmpty) 'keyword': keyword,
        'web_location': 333.1365,
      },
    );
    if (res.data['code'] == 0) {
      return Success(
        DynMentionData.fromJson(res.data['data']).groups,
      );
    } else {
      return Error(res.data['message']);
    }
  }
}
