import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// #336 的一次性对照：基线 `RcmdVideoItemModel.fromJson` /
/// `RcmdVideoItemAppModel.fromJson` 与 `_filterWebRcmd` / `_filterAppRcmd`
/// 的前半（goto / 广告 / 可播放）对同一份样本的投影，与 Rust 快照逐字段一致。
///
/// 那几段 Dart 已随本次迁移从 `lib/` 删除，这里**原样抄了一份**放在测试里
/// （刻意不 import `lib/`，未打 SDK 补丁的机器也能跑）。随下一次动推荐时
/// 一并删除；`*.rust.json` 快照长期保留。
///
/// 样本是 2026-11-29 匿名抓的真实响应，已脱敏，见
/// `rust/crates/bili-api/tests/video_rcmd_golden.rs`。
void main() {
  const dir = 'rust/crates/bili-api/tests/fixtures/video_rcmd';

  Map<String, dynamic> load(String name) =>
      jsonDecode(File('$dir/$name').readAsStringSync()) as Map<String, dynamic>;
  List<Map<String, dynamic>> snapshot(String name) =>
      (jsonDecode(File('$dir/$name').readAsStringSync()) as List)
          .cast<Map<String, dynamic>>();

  for (final name in ['web', 'desktop']) {
    test('$name：Web 接口的投影与旧解析一致', () {
      final raw = load('$name.raw.json');
      final old = [
        for (final i in raw['data']['item'] as List)
          if (i['goto'] == 'av') _oldWeb(i as Map<String, dynamic>),
      ];
      final rust = snapshot('$name.rust.json');
      expect(rust.length, old.length);
      for (var n = 0; n < old.length; n++) {
        expect(_pick(rust[n], old[n].keys), old[n], reason: '$name 第 $n 条');
      }
    });
  }

  test('app：App 接口的投影与旧解析一致', () {
    final raw = load('app.raw.json');
    final old = [
      for (final i in raw['data']['items'] as List)
        if (!_oldAppHardFiltered(i as Map<String, dynamic>)) _oldApp(i),
    ];
    final rust = snapshot('app.rust.json');
    expect(rust.length, old.length);
    for (var n = 0; n < old.length; n++) {
      expect(_pick(rust[n], old[n].keys), old[n], reason: 'app 第 $n 条');
    }
  });
}

Map<String, dynamic> _pick(Map<String, dynamic> m, Iterable<String> keys) => {
  for (final k in keys) k: m[k],
};

/// 基线 `RcmdVideoItemModel.fromJson`，字段名换成 Rust 快照的。
Map<String, dynamic> _oldWeb(Map<String, dynamic> json) => {
  'aid': json['id'],
  'bvid': json['bvid'],
  'cid': json['cid'],
  'goto': json['goto'],
  'uri': json['uri'],
  'cover': json['pic'],
  'title': json['title'],
  'duration': json['duration'],
  'pubdate': json['pubdate'],
  'owner_mid': json['owner']?['mid'],
  'owner_name': json['owner']?['name'],
  'owner_face': json['owner']?['face'],
  'view': json['stat']?['view'],
  'like': json['stat']?['like'],
  'danmaku': json['stat']?['danmaku'],
  'is_followed': json['is_followed'] == 1,
  'rcmd_reason': json['rcmd_reason']?['content'],
};

/// 基线 `_filterAppRcmd` 里与用户设置无关的那一半。
bool _oldAppHardFiltered(Map<String, dynamic> i) =>
    i['card_goto'] == 'ad_av' ||
    i['card_goto'] == 'ad_web_s' ||
    i['ad_info'] != null ||
    i['can_play'] != 1;

/// 基线 `RcmdVideoItemAppModel.fromJson`（含 `RcmdStat`、`RcmdOwner`、
/// `ThreePoint`）。`bvid` 只在响应里自带时比对：缺省时基线用
/// `IdUtils.av2bv` 推，那段算法由 Rust 的 `bvid` 单测覆盖，不在这里再抄一遍。
Map<String, dynamic> _oldApp(Map<String, dynamic> json) {
  final goto = json['card_goto'];
  String? rcmdReason = json['rcmd_reason'];
  if (rcmdReason == '竖屏') rcmdReason = null;
  int? like;
  if (rcmdReason != null && rcmdReason.contains('赞')) {
    like = _parseNum(rcmdReason);
  }
  final isFollowed = const {'已关注', '新关注'}.contains(rcmdReason);
  if (isFollowed) rcmdReason = null;
  List<Map<String, dynamic>>? dislike;
  List<Map<String, dynamic>>? feedback;
  for (final elem in (json['three_point_v2'] as List?) ?? const []) {
    List<Map<String, dynamic>>? reasons() => (elem['reasons'] as List?)
        ?.map((r) => {'id': r['id'], 'name': r['name'], 'toast': r['toast']})
        .toList();
    switch (elem['type']) {
      case 'feedback':
        feedback = reasons();
      case 'dislike':
        dislike = reasons();
    }
  }
  return {
    'aid': json['player_args']?['aid'] ?? int.tryParse(json['param'] ?? ''),
    if (json['bvid'] != null) 'bvid': json['bvid'],
    'cid': json['player_args']?['cid'],
    'cover': json['cover'],
    'view': _parseNum(json['cover_left_text_1'] ?? ''),
    'danmaku': _parseNum(json['cover_left_text_2'] ?? ''),
    'like': like,
    'duration': json['player_args']?['duration'] ?? 0,
    'title': json['title'],
    'goto': goto,
    'owner_name': goto == 'av'
        ? (json['args']?['up_name'] ?? '')
        : (json['desc_button']?['text'] ?? ''),
    'owner_mid': json['args']?['up_id'] ?? 0,
    'rcmd_reason': rcmdReason,
    'is_followed': isFollowed,
    'param': int.parse(json['param']),
    'uri': json['uri'],
    'talk_back': json['talk_back'],
    'pgc_badge': goto == 'bangumi' ? json['cover_right_text'] : null,
    'card_type': json['card_type'],
    'desc': json['desc'],
    'dislike_reasons': dislike,
    'feedbacks': feedback,
  };
}

/// 基线 `NumUtils.parseNum`。
int _parseNum(String s) {
  if (s == '-') return 0;
  try {
    final m = RegExp(r'([\d\.]+)([千万亿])?').firstMatch(s)!;
    var n = double.parse(m.group(1)!);
    n *= switch (m.group(2)) {
      '千' => 1000,
      '万' => 10000,
      '亿' => 100000000,
      _ => 1,
    };
    return n.toInt();
  } catch (_) {
    return 0;
  }
}
