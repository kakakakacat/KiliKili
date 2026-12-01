import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// 话题 feed / 折叠与 @ 提及搜索（#488）的一次性基线对照，机制见
/// ADR-011 决策五。
///
/// `lib/models_new/dynamic/dyn_topic_feed/*` 与 `dyn_mention/{data,group}`
/// 已随本次迁移删除，下面的 `_Baseline*` 是迁移前那几个 `fromJson` 的
/// **逐行转写**（取自合并前的 `main`），外加
/// `lib/pages/dynamics_topic/controller.dart` 的 `getDataList` 里那两条
/// 判定（到底、排序回落）。动态卡本体（`DynamicItemModel`）不在这里比：
/// 它仍由 Dart 从 Rust 带回的原始 JSON 构造，只核对原始 JSON 对上了位置。
///
/// 转发列表的对照不在这里：它的期望值由基线编码器与 widget 分类的转写
/// 直接生成（`tool/fixture-gen/dyn_repost_fixture.dart`），Rust 测试拿它比。
///
/// 本测试**刻意不 import `lib/`**（AGENTS.md §5）。
///
/// 原样保留并在断言里点名的不一致：
///
/// 1. 排序项基线对 `sortBy` / `sortName` 用 `!`，缺一个就在点击或绘制时
///    抛；迁移后整项丢掉。对照时先滤掉基线会抛的那些项。
/// 2. 折叠卡的 `foldDesc!` 同理：缺了基线抛，迁移后是空串（样本里不缺）。
void main() {
  const dir = 'rust/crates/bili-api/tests/fixtures/dyn_list';

  dynamic read(String name) =>
      jsonDecode(File('$dir/$name').readAsStringSync());

  void checkTopic(String raw, String snapshot) {
    final data = (read(raw) as Map<String, dynamic>)['data'];
    final b = _BaselineTopicCardList.fromJson(
      data['topic_card_list'] as Map<String, dynamic>,
    );
    final s = read(snapshot) as Map<String, dynamic>;

    expect(s['offset'], b.offset);
    // controller.getDataList：`if (response.hasMore == false) isEnd = true;`
    expect(s['is_end'], b.hasMore == false);
    // controller.getDataList：`sortBy = topicSortByConf?.showSortBy ?? 0;`
    expect(s['sort_by'], b.topicSortByConf?.showSortBy ?? 0);
    final options = [
      for (final o in b.topicSortByConf?.allSortBy ?? const <_BaselineSort>[])
        if (o.sortBy != null && o.sortName != null)
          {'sort_by': o.sortBy, 'name': o.sortName},
    ];
    expect(s['sort_options'], options);

    final cards = s['cards'] as List;
    expect(cards.length, b.items!.length);
    for (var i = 0; i < cards.length; i++) {
      final card = cards[i] as Map<String, dynamic>;
      final item = b.items![i];
      expect(card['topic_type'], item.topicType);
      final dynId = item.dynamicCardItem?['id_str'];
      expect(card['dynamic_id_str'], dynId);
      expect(card['raw_id_str'], dynId);
      final fold = card['fold'] as Map<String, dynamic>?;
      expect(fold == null, item.foldCardItem == null);
      if (fold != null) {
        expect(fold['count'], item.foldCardItem!.foldCount);
        expect(fold['desc'], item.foldCardItem!.foldDesc);
      }
    }
  }

  test('话题 feed：Rust 快照与基线逐字段一致', () {
    checkTopic('topic_feed.raw.json', 'topic_feed.rust.json');
    // 样本里有两项排序是基线会抛的，确认它们确实被丢掉了。
    final raw = (read('topic_feed.raw.json') as Map)['data']['topic_card_list'];
    expect((raw['topic_sort_by_conf']['all_sort_by'] as List).length, 5);
    expect(
      ((read('topic_feed.rust.json') as Map)['sort_options'] as List).length,
      3,
    );
  });

  test('话题折叠：Rust 快照与基线逐字段一致', () {
    checkTopic('topic_fold.raw.json', 'topic_fold.rust.json');
  });

  test('@ 提及搜索：Rust 快照与基线逐字段一致', () {
    final data = (read('mention.raw.json') as Map<String, dynamic>)['data'];
    final b = _BaselineMentionData.fromJson(data as Map<String, dynamic>);
    final s = read('mention.rust.json') as List;
    expect(s.length, b.groups!.length);
    for (var i = 0; i < s.length; i++) {
      final group = s[i] as Map<String, dynamic>;
      final bg = b.groups![i];
      expect(group['name'], bg.groupName);
      final users = group['users'] as List;
      // 基线的 `items` 可以是 null（界面当空组），迁移后是空列表。
      expect(users.length, bg.items?.length ?? 0);
      for (var j = 0; j < users.length; j++) {
        final u = users[j] as Map<String, dynamic>;
        final bu = bg.items![j];
        expect(u['uid'], bu.uid);
        expect(u['name'], bu.name);
        expect(u['face'], bu.face);
        expect(u['fans'], bu.fans);
      }
    }
  });
}

// ---------------------------------------------------------------- 基线转写

class _BaselineSort {
  int? sortBy;
  String? sortName;

  _BaselineSort({this.sortBy, this.sortName});

  factory _BaselineSort.fromJson(Map<String, dynamic> json) => _BaselineSort(
    sortBy: json['sort_by'] as int?,
    sortName: json['sort_name'] as String?,
  );
}

class _BaselineSortConf {
  List<_BaselineSort>? allSortBy;
  int? showSortBy;

  _BaselineSortConf({this.allSortBy, this.showSortBy});

  factory _BaselineSortConf.fromJson(Map<String, dynamic> json) =>
      _BaselineSortConf(
        allSortBy: (json['all_sort_by'] as List<dynamic>?)
            ?.map((e) => _BaselineSort.fromJson(e as Map<String, dynamic>))
            .toList(),
        showSortBy: json['show_sort_by'] as int?,
      );
}

class _BaselineFold {
  int? foldCount;
  String? foldDesc;

  _BaselineFold({this.foldCount, this.foldDesc});

  factory _BaselineFold.fromJson(Map<String, dynamic> json) => _BaselineFold(
    foldCount: json['fold_count'] as int?,
    foldDesc: json['fold_desc'] as String?,
  );
}

class _BaselineTopicCardItem {
  _BaselineFold? foldCardItem;

  /// 基线这里是 `DynamicItemModel.fromJson(...)`；迁移后仍由 Dart 从原始
  /// JSON 构造，这里只留原始 Map。
  Map<String, dynamic>? dynamicCardItem;
  String? topicType;

  _BaselineTopicCardItem({
    this.dynamicCardItem,
    this.foldCardItem,
    this.topicType,
  });

  factory _BaselineTopicCardItem.fromJson(Map<String, dynamic> json) =>
      _BaselineTopicCardItem(
        dynamicCardItem: json['dynamic_card_item'] as Map<String, dynamic>?,
        foldCardItem: json['fold_card_item'] == null
            ? null
            : _BaselineFold.fromJson(
                json['fold_card_item'] as Map<String, dynamic>,
              ),
        topicType: json['topic_type'] as String?,
      );
}

class _BaselineTopicCardList {
  bool? hasMore;
  List<_BaselineTopicCardItem>? items;
  String? offset;
  _BaselineSortConf? topicSortByConf;

  _BaselineTopicCardList({
    this.hasMore,
    this.items,
    this.offset,
    this.topicSortByConf,
  });

  factory _BaselineTopicCardList.fromJson(Map<String, dynamic> json) =>
      _BaselineTopicCardList(
        hasMore: json['has_more'] as bool?,
        items: (json['items'] as List<dynamic>?)
            ?.map(
              (e) => _BaselineTopicCardItem.fromJson(e as Map<String, dynamic>),
            )
            .toList(),
        offset: json['offset'] as String?,
        topicSortByConf: json['topic_sort_by_conf'] == null
            ? null
            : _BaselineSortConf.fromJson(
                json['topic_sort_by_conf'] as Map<String, dynamic>,
              ),
      );
}

class _BaselineMentionItem {
  final String? face;
  final int? fans;
  final String? name;
  final String? uid;

  _BaselineMentionItem({this.face, this.fans, this.name, this.uid});

  factory _BaselineMentionItem.fromJson(Map<String, dynamic> json) =>
      _BaselineMentionItem(
        face: json['face'] as String?,
        fans: json['fans'] as int?,
        name: json['name'] as String?,
        uid: json['uid'] as String?,
      );
}

class _BaselineMentionGroup {
  String? groupName;
  List<_BaselineMentionItem>? items;

  _BaselineMentionGroup({this.groupName, this.items});

  factory _BaselineMentionGroup.fromJson(Map<String, dynamic> json) =>
      _BaselineMentionGroup(
        groupName: json['group_name'] as String?,
        items: (json['items'] as List<dynamic>?)
            ?.map(
              (e) => _BaselineMentionItem.fromJson(e as Map<String, dynamic>),
            )
            .toList(),
      );
}

class _BaselineMentionData {
  List<_BaselineMentionGroup>? groups;

  _BaselineMentionData({this.groups});

  factory _BaselineMentionData.fromJson(Map<String, dynamic> json) =>
      _BaselineMentionData(
        groups: (json['groups'] as List<dynamic>?)
            ?.map(
              (e) => _BaselineMentionGroup.fromJson(e as Map<String, dynamic>),
            )
            .toList(),
      );
}
