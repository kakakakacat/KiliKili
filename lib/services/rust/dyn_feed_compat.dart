import 'dart:convert';

import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/rust/api/dyn_feed.dart' as api;
import 'package:kilikili/rust/api/dyn_list.dart' as list_api;
import 'package:kilikili/rust/api/dyn_read.dart' as read_api;

/// 关注动态流（Rust，#485）、空间动态 / 动态搜索 / 动态详情（#486）与
/// 话题 feed（#488）→ 卡片组件仍在用的 `DynamicItemModel`。
///
/// ## 为什么留
///
/// 请求、过滤、自动续取、折叠范围、「点开去哪」都已在 Rust
/// （`bili_domain::dyn_card` / `bili_api::dyn_feed`）。卡片组件
/// （`lib/pages/dynamics/widgets/*`，37 个文件）还在吃 `DynamicItemModel`。
/// 随 #488 话题 feed 迁走，这个模型已经**没有 Dart 生产者**了，各来源都是
/// Rust 带回原始 JSON、这里交给 `DynamicItemModel.fromJson`（图文详情
/// #487 在 `lib/pages/article/controller.dart` 里同样这么转）。按
/// `follow_compat.dart` 的先例只做这一层容器转换。
///
/// ## 随哪单删
///
/// 卡片组件改吃 Rust `DynCard` 时（Slint 动态的后续单），本文件与
/// `DynFeedItem.rawJson`、`DynDetailData.rawJson`、
/// `TopicFeedCard.dynamicRawJson` 一起删。
extension RustDynFeedCompat on api.DynFeedData {
  List<DynamicItemModel> toItemModels() => [
    for (final e in items)
      DynamicItemModel.fromJson(jsonDecode(e.rawJson) as Map<String, dynamic>)
        // 折叠：Rust 判过的结果覆盖原始 JSON 的 `visible`。
        ..visible = !e.hidden,
  ];
}

/// 动态详情（Rust，#486）→ 详情页仍在用的 `DynamicItemModel`。理由同上。
extension RustDynDetailCompat on read_api.DynDetailData {
  DynamicItemModel toItemModel() =>
      DynamicItemModel.fromJson(jsonDecode(rawJson) as Map<String, dynamic>);
}

/// 话题 feed 的一项（Rust，#488）。动态卡在这里转成卡片组件仍在用的
/// `DynamicItemModel`，理由同上；**每页只转一次**——卡片组件会改模型上的
/// 可变状态（展开、点赞），在 `itemBuilder` 里现转会把它们丢掉。
typedef TopicFeedEntry = ({
  DynamicItemModel? card,
  list_api.TopicFoldCard? fold,
  String? topicType,
});

extension RustTopicFeedCompat on list_api.TopicFeedPage {
  /// 折叠判定不覆盖：基线话题 feed 直接 `DynamicItemModel.fromJson`，
  /// 不像关注动态流那样折叠。
  List<TopicFeedEntry> toEntries() => [
    for (final e in cards)
      (
        card: e.dynamicRawJson == null
            ? null
            : DynamicItemModel.fromJson(
                jsonDecode(e.dynamicRawJson!) as Map<String, dynamic>,
              ),
        fold: e.fold,
        topicType: e.topicType,
      ),
  ];
}

/// 「点开去哪」的输入。卡片组件吃的是 `DynamicItemModel`（各来源都经
/// 本文件转换），所以从 `DynamicItemModel` 取；判定本身在 Rust
/// （`bili_domain::dyn_card::open_target`）。随 `DynamicItemModel` 一起删。
extension DynamicItemOpenInput on DynamicItemModel {
  api.DynOpenInput toOpenInput() {
    final major = modules.moduleDynamic?.major;
    final medialist = major?.medialist;
    return api.DynOpenInput(
      dynType: type ?? '',
      idStr: idStr?.toString(),
      commentType: basic?.commentType,
      linkFolded: linkFolded,
      archive: major?.archive?._toOpen(),
      ugcSeason: major?.ugcSeason?._toOpen(),
      pgc: major?.pgc?._toOpen(),
      courses: major?.courses?._toOpen(),
      liveId: major?.live?.id,
      liveRcmdRoomId: major?.liveRcmd?.roomId,
      subscriptionRoomId:
          major?.subscriptionNew?.liveRcmd?.content?.livePlayInfo?.roomId,
      medialistId: medialist?.id?.toString(),
      medialistCover: medialist?.cover,
      medialistJumpUrl: medialist?.jumpUrl,
      hasMedialist: medialist != null,
    );
  }
}

extension on DynamicArchiveModel {
  api.DynOpenArchive _toOpen() => api.DynOpenArchive(
    id: id,
    aid: aid,
    bvid: bvid,
    cover: cover,
    title: title,
    jumpUrl: jumpUrl,
    archiveType: type,
    epid: epid,
  );
}
