import 'dart:convert';
import 'dart:io';

import 'package:kilikili/grpc/bilibili/app/dynamic/v2.pb.dart';

/// 动态转发列表（App gRPC `RepostList`，#488）的 golden fixture 生成器。
///
/// 链条同 `space_search_archive_fixture.dart`：
///
/// ```text
/// <name>.source.json   人写的样本（proto3 JSON 形式）
///   ↓ 基线的 protobuf 编码器
/// <name>.raw.pb        原始字节，Rust 解码器的输入
///   ↓ 基线解码 + 下面的 _baseline*（迁移前 widget 分类逻辑的逐行转写）
/// <name>.dart.json     期望值，Rust 测试直接拿它比
/// ```
///
/// 这条接口**抓不到真实响应**：走 app 的 gRPC 网关，要设备指纹与
/// access_key。样本里**刻意**放了没有消费方的字段（`module_stat`、
/// `nickname_color`、`icon`、`size`……）与几种「类型对、内容缺」的模块，
/// 让 Rust 的「跳过未知字段」与「缺子消息当空实例」真的被测到。
///
/// `_baseline*` 转写自迁移前的
/// `lib/pages/common/dyn/repost_list/widgets/item.dart`（`build` 里挑模块的
/// 循环、`_parseSummary`、`_parseDesc`），只把「画什么」换成「记下来」，
/// 不许顺手修正任何怪异之处。
///
/// 用法: fvm dart run tool/fixture-gen/dyn_repost_fixture.dart
const fixtureDir = 'rust/crates/bili-api/tests/fixtures/dyn_list';

void main() {
  final source = File('$fixtureDir/repost_list.source.json');
  final rsp = RepostListRsp()
    ..mergeFromProto3Json(jsonDecode(source.readAsStringSync()));
  final raw = File('$fixtureDir/repost_list.raw.pb')
    ..writeAsBytesSync(rsp.writeToBuffer());
  // 从重新解码的结果出发：期望值必须是「字节里有什么」。
  final decoded = RepostListRsp.fromBuffer(raw.readAsBytesSync());
  final baseline = {
    'items': [for (final item in decoded.list) _baselineItem(item)],
    'offset': decoded.offset,
    'has_more': decoded.hasMore,
    'total_count': decoded.totalCount.toInt(),
  };
  File('$fixtureDir/repost_list.dart.json').writeAsStringSync(
    '${const JsonEncoder.withIndent('  ').convert(baseline)}\n',
  );
}

Map<String, dynamic> _node({
  required String kind,
  String text = '',
  String url = '',
  String icon = 'none',
  double emoteScale = 1,
  int voteId = 0,
  List<Map<String, dynamic>> pics = const [],
}) => {
  'kind': kind,
  'text': text,
  'url': url,
  'icon': icon,
  'emote_scale': emoteScale,
  'vote_id': voteId,
  'pics': pics,
};

Map<String, dynamic> _baselineItem(DynamicItem item) {
  ModuleAuthor? moduleAuthor;
  ModuleOpusSummary? moduleOpusSummary = item.extend.hasOpusSummary()
      ? item.extend.opusSummary
      : null;
  ModuleDesc? moduleDesc;

  for (final module in item.modules) {
    switch (module.moduleType) {
      case DynModuleType.module_author:
        moduleAuthor = module.moduleAuthor;
      case DynModuleType.module_opus_summary:
        moduleOpusSummary ??= module.moduleOpusSummary;
      case DynModuleType.module_desc:
        moduleDesc = module.moduleDesc;
      default:
    }
  }

  final author = moduleAuthor?.author;
  return {
    'dyn_id_str': item.extend.dynIdStr,
    'author': author == null
        ? null
        : {
            'mid': author.mid.toInt(),
            'name': author.name,
            'face': author.face,
            'sign': author.sign,
            'level': author.level,
            'is_senior_member': author.isSeniorMember == 1,
            'pendant_image': author.hasPendant() ? author.pendant.image : null,
            'vip_status': author.hasVip() ? author.vip.status : null,
            'vip_type': author.hasVip() ? author.vip.type : null,
            'official_type': author.hasOfficial() ? author.official.type : null,
          },
    'ptime_label_text': moduleAuthor?.ptimeLabelText ?? '',
    'nodes': moduleOpusSummary != null
        ? _baselineSummary(moduleOpusSummary.summary.text.nodes)
        : moduleDesc != null
        ? _baselineDesc(moduleDesc.desc)
        : <Map<String, dynamic>>[],
  };
}

List<Map<String, dynamic>> _baselineSummary(List<TextNode> nodes) {
  final children = <Map<String, dynamic>>[];
  for (final e in nodes) {
    switch (e.nodeType) {
      case TextNode_TextNodeType.EMOTE when e.hasEmote():
        final emote = e.emote;
        final emoteSize = emote.emoteWidth;
        final size = (emoteSize.hasEmojiSize() ? emoteSize.emojiSize : 1) * 1.0;
        children.add(
          _node(
            kind: 'emote',
            url: emote.emoteUrl,
            text: emote.rawText.words,
            emoteScale: size,
          ),
        );

      default:
        if (e.hasLink()) {
          final link = e.link;
          switch (link.linkTypeEnum) {
            case LinkNodeType.REPOST_PIC_DYN_URL || LinkNodeType.REPOST_PIC_URL
                when link.hasLinkPics():
              children.add(
                _node(
                  kind: 'pics',
                  pics: [
                    for (final p in link.linkPics.items)
                      {
                        'src': p.src,
                        'width': p.width.toInt(),
                        'height': p.height.toInt(),
                      },
                  ],
                ),
              );

            case LinkNodeType.VOTE when link.hasBizId():
              children.add(
                _node(
                  kind: 'vote',
                  text: e.rawText,
                  voteId: int.tryParse(link.bizId) ?? -1,
                ),
              );

            default:
              final icon = switch (link.linkTypeEnum) {
                LinkNodeType.URL => 'url',
                LinkNodeType.OGV_SS || LinkNodeType.OGV_EP => 'play',
                _ => 'none',
              };
              children.add(
                _node(
                  kind: 'link',
                  icon: icon,
                  text: link.hasShowText() ? link.showText.words : e.rawText,
                  url: link.link,
                ),
              );
          }
        } else {
          children.add(_node(kind: 'text', text: e.rawText));
        }
    }
  }
  return children;
}

List<Map<String, dynamic>> _baselineDesc(List<Description> desc) {
  final children = <Map<String, dynamic>>[];
  for (final e in desc) {
    switch (e.type) {
      case DescType.desc_type_emoji:
        final size = (e.hasEmojiSize() ? e.emojiSize : 1) * 1.0;
        children.add(
          _node(kind: 'emote', url: e.uri, text: e.text, emoteScale: size),
        );
      default:
        final hasUri = e.hasUri();
        children.add(
          hasUri
              ? _node(kind: 'link', text: e.text, url: e.uri)
              : _node(kind: 'text', text: e.text),
        );
    }
  }
  return children;
}
