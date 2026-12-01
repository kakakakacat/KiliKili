import 'dart:convert';

import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/rust/api/dyn_feed.dart' as api;
import 'package:kilikili/rust/api/dyn_read.dart' as read_api;

/// 关注动态流（Rust，#485）与空间动态 / 动态搜索 / 动态详情（#486）→
/// 卡片组件仍在用的 `DynamicItemModel`。
///
/// ## 为什么留
///
/// 请求、过滤、自动续取、折叠范围、「点开去哪」都已在 Rust
/// （`bili_domain::dyn_card` / `bili_api::dyn_feed`）。卡片组件
/// （`lib/pages/dynamics/widgets/*`，37 个文件）还在吃 `DynamicItemModel`，
/// 而这个模型另有图文详情、话题 feed 这几个 Dart 生产者没迁（#487、#488；
/// #486 的动态详情、空间动态、动态搜索已在 Rust，同样经这里转换）。现在
/// 把组件改成直接吃 FRB 类型，等于让两个模型同时喂同一套组件。所以按
/// `follow_compat.dart` 的先例只做一层
/// 容器转换：Rust 把留下的每条卡片的原始 JSON 一并带回，这里交给
/// `DynamicItemModel.fromJson`。
///
/// ## 随哪单删
///
/// `DynamicItemModel` 的最后一个 Dart 生产者迁走时（#487 / #488 之后），
/// 卡片组件改吃 Rust `DynCard`，本文件与 `DynFeedItem.rawJson`、
/// `DynDetailData.rawJson` 一起删。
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

/// 「点开去哪」的输入。卡片来源不止关注动态流（详情、空间动态、话题
/// 等还在 Dart 解析），所以从 `DynamicItemModel` 取；判定本身在 Rust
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
