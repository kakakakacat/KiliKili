import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// #487 的一次性对照：旧 `ArticleContentModel.fromJson` + `opus_content.dart`
/// 的取值规则（段落类型、节点文字、字号回退链、颜色、长图判定、链接卡
/// 「点开去哪」）与 Rust 快照逐项一致。刻意不 import `lib/`，以便未打 SDK
/// 补丁时运行；旧规则按删除前的 Dart 原样抄在下面。样本是手工构造的。
void main() {
  const dir = 'rust/crates/bili-api/tests/fixtures/article';

  Map<String, dynamic> load(String name) =>
      jsonDecode(File('$dir/$name').readAsStringSync()) as Map<String, dynamic>;

  // ---- 旧规则 ----
  double fontLevel2Size(String? fontLevel) => switch (fontLevel) {
    'small' => 13.0,
    'xxLarge' => 24.0,
    _ => 16.0,
  };

  double? parseDimension(dynamic value) =>
      value is num && value > 0 ? value.toDouble() : null;

  int? safeToInt(dynamic value) => switch (value) {
    int _ => value,
    String _ => int.tryParse(value),
    num _ => value.toInt(),
    _ => null,
  };

  // `_node2Widget` / `_getSpan` / `_getStyle` 的字号：style?.fontSize ??
  // word.effectiveFontSize ?? 16。
  List<Object?> oldNode(Map<String, dynamic> n) {
    final type = n['type'];
    final rich = n['rich'] as Map<String, dynamic>?;
    if (type == 'TEXT_NODE_TYPE_RICH' && rich != null) {
      final style = rich['style'] as Map<String, dynamic>?;
      final size = style != null ? fontLevel2Size(style['font_level']) : 16.0;
      if (rich['type'] == 'RICH_TEXT_NODE_TYPE_EMOJI') {
        final emoji = rich['emoji'] as Map<String, dynamic>;
        String? ne(Object? s) => s is String && s.isNotEmpty ? s : null;
        return [
          'Emoji',
          rich['orig_text'],
          size,
          ne(emoji['webp_url']) ??
              ne(emoji['gif_url']) ??
              ne(emoji['icon_url']),
          (emoji['size'] ?? 1).toDouble(),
        ];
      }
      return ['Rich', rich['text'], size, rich['type'], rich['jump_url']];
    }
    if (type == 'TEXT_NODE_TYPE_FORMULA' && n['formula'] != null) {
      return ['Formula', n['formula']['latex_content'], 16.0];
    }
    final word = n['word'] as Map<String, dynamic>?;
    final style = word?['style'] as Map<String, dynamic>?;
    double? fontSize;
    if (word?['font_size'] case final num raw when raw != 0) {
      fontSize = raw.toDouble();
    }
    final effective = fontSize ?? fontLevel2Size(word?['font_level']);
    int? color;
    if (word?['color'] case final String raw when raw.startsWith('#')) {
      color = 0xFF000000 | int.parse(raw.substring(1), radix: 16);
    }
    return [
      'Word',
      word?['words'],
      style != null ? fontLevel2Size(style['font_level']) : effective,
      color,
      style?['bold'] == true,
    ];
  }

  List<Object?> newNode(Map<String, dynamic> n) => switch (n['kind']) {
    'Emoji' => [
      'Emoji',
      n['text'],
      n['font_size'],
      n['emoji_url'],
      n['emoji_size'],
    ],
    'Rich' => [
      'Rich',
      n['text'],
      n['font_size'],
      n['rich_type'],
      n['jump_url'],
    ],
    'Formula' => ['Formula', n['text'], n['font_size']],
    _ => ['Word', n['text'], n['font_size'], n['color'], n['bold']],
  };

  List<List<Object?>> oldNodes(Map<String, dynamic>? text) => [
    for (final n in (text?['nodes'] as List? ?? const []))
      oldNode(n as Map<String, dynamic>),
  ];

  List<Object?> oldPic(Map<String, dynamic> p) {
    final w = parseDimension(p['width']);
    final h = parseDimension(p['height']);
    return [p['url'], w, h, w != null && h != null && h / w > 2.6];
  }

  // 旧 `opus_content.dart` 链接卡 onTap 的去向。
  String? oldCardTap(Map<String, dynamic> card) {
    final type = card['type'];
    Map<String, dynamic>? info(String key) =>
        (card[key] as Map<String, dynamic>?)?['info'] as Map<String, dynamic>?;
    switch (type) {
      case 'LINK_CARD_TYPE_ITEM_NULL' || 'LINK_CARD_TYPE_GOODS':
        return null;
      case 'LINK_CARD_TYPE_VOTE':
        return 'Vote:${safeToInt(card['vote']?['vote_id']) ?? int.parse(card['oid'])}';
      case 'LINK_CARD_TYPE_EVA3_USER':
        return 'Member:${info('eva3_user')!['user']['mid']}';
      case 'LINK_CARD_TYPE_EVA3_VOTE':
        return 'Vote:${int.parse(info('eva3_vote')!['vote_id'])}';
    }
    final String? url = switch (type) {
      'LINK_CARD_TYPE_UGC' => card['ugc']['jump_url'],
      'LINK_CARD_TYPE_COMMON' => card['common']['jump_url'],
      'LINK_CARD_TYPE_LIVE' => card['live']['jump_url'],
      'LINK_CARD_TYPE_OPUS' => card['opus']['jump_url'],
      'LINK_CARD_TYPE_MUSIC' => card['music']['jump_url'],
      'LINK_CARD_TYPE_EVA3_VIDEO' => info('eva3_video')!['jump_url'],
      'LINK_CARD_TYPE_EVA3_OPUS' => info('eva3_opus')!['jump_url'],
      'LINK_CARD_TYPE_EVA3_TOY' => info('eva3_toy')!['jump_uri'],
      'LINK_CARD_TYPE_EVA3_COMMENT' => card['eva3_comment']['resource_url'],
      _ => null,
    };
    return url != null && url.isNotEmpty ? 'Url:$url' : null;
  }

  test('图文段落与旧解析逐项一致', () {
    final raw = load('opus_detail.raw.json');
    final snapshot = load('opus_detail.expected.json');
    final modules = raw['data']['item']['modules'] as List;
    final paragraphs =
        modules.firstWhere(
              (m) => m['module_type'] == 'MODULE_TYPE_CONTENT',
            )['module_content']['paragraphs']
            as List;
    final blocks = snapshot['blocks'] as List;
    expect(blocks.length, paragraphs.length);

    final images = <String>[];
    for (var i = 0; i < paragraphs.length; i++) {
      final p = paragraphs[i] as Map<String, dynamic>;
      final b = blocks[i] as Map<String, dynamic>;
      final paraType = p['para_type'] as int;
      expect(b['para_type'], paraType, reason: '段 $i');
      expect(b['align'], p['align'] ?? 0, reason: '段 $i');
      final newNodes = [
        for (final n in b['nodes'] as List) newNode(n as Map<String, dynamic>),
      ];
      switch (paraType) {
        case 1 || 4 || 99:
          final old = p['text'] != null
              ? oldNodes(p['text'])
              : [
                  for (final c in p['blockquote']['children'] as List)
                    ...oldNodes(c['text']),
                ];
          expect(newNodes, old, reason: '段 $i');
        case 8:
          expect(newNodes, oldNodes(p['heading']), reason: '段 $i');
        case 2:
          final pics = p['pic']['pics'] as List;
          if (pics.isNotEmpty) images.add(pics.first['url']);
          expect(
            [
              for (final x in b['pics'] as List)
                [x['url'], x['width'], x['height'], x['is_long_pic']],
            ],
            [for (final x in pics) oldPic(x)],
            reason: '段 $i',
          );
        case 3:
          final pic = p['line']?['pic'];
          expect(
            [for (final x in b['pics'] as List) x['url']],
            [?pic?['url']],
            reason: '段 $i',
          );
        case 5:
          final list = p['list'] as Map<String, dynamic>;
          final children = list['children'] as List?;
          final old = children != null && children.isNotEmpty
              ? [
                  for (final c in children)
                    [
                      for (final cc in c['children'] as List)
                        ...oldNodes(cc['text']),
                    ],
                ]
              : [
                  for (final item in list['items'] as List)
                    oldNodes(item as Map<String, dynamic>),
                ];
          expect(
            [
              for (final item in b['list_items'] as List)
                [
                  for (final n in item['nodes'] as List)
                    newNode(n as Map<String, dynamic>),
                ],
            ],
            old,
            reason: '段 $i',
          );
        case 6:
          final card = p['link_card']['card'] as Map<String, dynamic>;
          final lc = b['link_card'] as Map<String, dynamic>;
          expect(lc['card_type'], card['type'], reason: '段 $i');
          final tap = lc['tap'] as Map<String, dynamic>?;
          final known = lc['kind'] != 'Unknown';
          expect(
            tap == null ? null : '${tap['kind']}:${tap['value']}',
            known ? oldCardTap(card) : null,
            reason: '段 $i',
          );
        case 7:
          final lang = p['code']['lang'] as String;
          expect(b['code']['content'], p['code']['content']);
          expect(
            b['code']['languages'],
            lang == 'language-clike'
                ? ['c', 'java']
                : [lang.replaceAll('language-', '').replaceAll('like', '')],
          );
      }
    }
    // 旧 `images()`：图片段的第一张。
    expect(snapshot['gallery'], images);
  });
}
