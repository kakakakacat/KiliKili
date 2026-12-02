import 'dart:math' as math;

import 'package:kilikili/common/assets.dart';
import 'package:kilikili/common/style.dart' as common_style;
import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/emote_tooltip.dart';
import 'package:kilikili/common/widgets/gesture/tap_gesture_recognizer.dart';
import 'package:kilikili/common/widgets/image/cached_network_svg_image.dart';
import 'package:kilikili/common/widgets/image/network_img_layer.dart';
import 'package:kilikili/common/widgets/image_grid/image_grid_view.dart';
import 'package:kilikili/common/widgets/image_viewer/hero.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/models/common/image_preview_type.dart';
import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/pages/article/view.dart';
import 'package:kilikili/pages/article/widgets/sliver_list_ext.dart';
import 'package:kilikili/pages/dynamics/widgets/vote.dart';
import 'package:kilikili/rust/api/article.dart';
import 'package:kilikili/utils/app_scheme.dart';
import 'package:kilikili/utils/extension/num_ext.dart';
import 'package:kilikili/utils/extension/theme_ext.dart';
import 'package:kilikili/utils/image_utils.dart';
import 'package:kilikili/utils/num_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:cached_network_image_ce/cached_network_image.dart';
import 'package:collection/collection.dart';
import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:font_awesome_flutter/font_awesome_flutter.dart';
import 'package:get/get_core/src/get_main.dart';
import 'package:get/get_navigation/src/extension_navigation.dart';
import 'package:material_design_icons_flutter/material_design_icons_flutter.dart';
import 'package:material_ui/material_ui.dart';
import 'package:re_highlight/languages/all.dart';
import 'package:re_highlight/re_highlight.dart';
import 'package:re_highlight/styles/github-dark.dart';
import 'package:re_highlight/styles/github.dart';

/// 图文 / 专栏正文。块模型与字号、颜色对比度、「点开去哪」都在 Rust
/// （`bili_domain::article`，#487）；这里只按块排版。
class OpusContent extends StatelessWidget {
  final List<ArticleBlock> opus;
  final ValueGetter<List<SourceModel>> images;
  final double maxWidth;
  final bool reverse;

  const OpusContent({
    super.key,
    required this.opus,
    required this.images,
    required this.maxWidth,
    required this.reverse,
  });

  static void _onTap(ArticleTap tap) {
    final value = tap.value;
    switch (tap.kind) {
      case ArticleTapKind.url:
        PiliScheme.routePushFromUrl(value);
      case ArticleTapKind.web:
        Get.toNamed('/webview', parameters: {'url': value});
      case ArticleTapKind.member:
        Get.toNamed('/member?mid=$value');
      case ArticleTapKind.vote:
        final id = int.tryParse(value);
        if (id != null) showVoteDialog(Get.context!, id);
      case ArticleTapKind.article:
        ArticlePage.toArticlePage(id: value, type: .read);
      case ArticleTapKind.video:
        PiliScheme.videoPush(null, value);
    }
  }

  static IconData? _richIcon(String? richType) => switch (richType) {
    'RICH_TEXT_NODE_TYPE_WEB' => Icons.link,
    'RICH_TEXT_NODE_TYPE_AV' => Icons.play_circle_outline_rounded,
    'RICH_TEXT_NODE_TYPE_VOTE' => Icons.bar_chart_rounded,
    'RICH_TEXT_NODE_TYPE_LOTTERY' => Icons.redeem_rounded,
    'RICH_TEXT_NODE_TYPE_LIVE' => Icons.live_tv,
    'RICH_TEXT_NODE_TYPE_COMMENT' => FontAwesomeIcons.comment,
    'RICH_TEXT_NODE_TYPE_GAME' => Icons.sports_esports_outlined,
    'RICH_TEXT_NODE_TYPE_MUSIC' => MdiIcons.musicCircleOutline,
    'RICH_TEXT_NODE_TYPE_GOODS' => Icons.shopping_bag_outlined,
    'RICH_TEXT_NODE_TYPE_MANGA' => Icons.newspaper,
    _ => null,
  };

  static double _richIconSize(String? richType) => switch (richType) {
    'RICH_TEXT_NODE_TYPE_COMMENT' => 16,
    'RICH_TEXT_NODE_TYPE_GAME' => 19,
    _ => 17,
  };

  static InlineSpan _node2Widget({
    required ArticleNode item,
    bool isQuote = false,
    required ColorScheme colorScheme,
    required _ColorFilter colorFilter,
  }) {
    switch (item.kind) {
      case ArticleNodeKind.emoji:
        final size = 20.0 * item.emojiSize;
        return WidgetSpan(
          rawText: item.text,
          child: emoteTooltipBuilder(
            url: item.emojiUrl,
            triggerMode: .tap,
            emote: item.text,
            jumpUrl: item.jumpUrl,
            colorScheme: colorScheme,
            child: NetworkImgLayer(
              width: size,
              height: size,
              src: item.emojiUrl,
              type: .emote,
            ),
          ),
        );
      case ArticleNodeKind.rich:
        final richType = item.richType;
        final isRich = richType != 'RICH_TEXT_NODE_TYPE_TEXT';
        final color = isRich ? colorScheme.primary : null;
        final iconData = _richIcon(richType);
        // 投票 / 抽奖的图标不随 isRich，恒为主色（同基线）。
        final iconColor =
            richType == 'RICH_TEXT_NODE_TYPE_VOTE' ||
                richType == 'RICH_TEXT_NODE_TYPE_LOTTERY'
            ? colorScheme.primary
            : color;
        final tap = item.tap;
        return TextSpan(
          style: _getStyle(item, color: color),
          children: [
            if (iconData != null)
              WidgetSpan(
                alignment: .middle,
                child: Icon(
                  iconData,
                  color: iconColor,
                  size: _richIconSize(richType),
                ),
              ),
            // 老专栏 HTML 的 <a> 没有 richType：上色可点，不加图标与空格。
            if (isRich && richType != null) const TextSpan(text: ' '),
            TextSpan(
              text: item.text,
              recognizer: tap == null
                  ? null
                  : (NoDeadlineTapGestureRecognizer()
                      ..onTap = () => _onTap(tap)),
            ),
          ],
        );
      case ArticleNodeKind.formula:
        final latex = item.text;
        return WidgetSpan(
          child: CachedNetworkSVGImage(
            cacheKey: latex,
            semanticsLabel: latex,
            '${HttpString.apiBaseUrl}/x/web-frontend/mathjax/tex?formula=${Uri.encodeComponent(latex)}',
            colorFilter: ColorFilter.mode(
              colorScheme.onSurfaceVariant,
              BlendMode.srcIn,
            ),
            alignment: .centerLeft,
            placeholderBuilder: (_) => Text(latex),
            errorBuilder: (_) => Text(latex),
          ),
        );
      case ArticleNodeKind.word:
        return _getSpan(
          item,
          colorFilter: colorFilter,
          defaultColor: isQuote ? colorScheme.onSurfaceVariant : null,
        );
    }
  }

  static TextStyle _getStyle(
    ArticleNode node, {
    Color? color,
    bool withSize = true,
  }) => TextStyle(
    decoration: node.strikethrough ? TextDecoration.lineThrough : null,
    decorationColor: color,
    fontStyle: node.italic ? .italic : null,
    fontWeight: node.bold ? .bold : null,
    color: color,
    fontSize: withSize ? node.fontSize : null,
  );

  static TextSpan _getSpan(
    ArticleNode word, {
    Color? defaultColor,
    required _ColorFilter colorFilter,
  }) {
    Color? color;
    if (word.color case final c? when colorFilter.readable(c)) {
      color = Color(c);
    }
    return TextSpan(
      text: word.text,
      style: _getStyle(word, color: color ?? defaultColor),
    );
  }

  Widget _linkCard(ColorScheme colorScheme, ArticleLinkCard card) {
    final outline = TextStyle(fontSize: 13, color: colorScheme.outline);
    Widget sub(String text) =>
        Text(text, maxLines: 1, overflow: .ellipsis, style: outline);
    Widget cover(String? src, {double width = 104}) => NetworkImgLayer(
      width: width,
      height: 65,
      src: src,
      borderRadius: const .all(.circular(6)),
    );
    Widget row(Widget leading, List<Widget> column, {int titleLines = 2}) =>
        Row(
          spacing: 10,
          children: [
            leading,
            Expanded(
              child: Column(
                crossAxisAlignment: .start,
                children: [
                  Expanded(
                    child: Text(
                      card.title!,
                      maxLines: titleLines,
                      overflow: .ellipsis,
                    ),
                  ),
                  ...column,
                ],
              ),
            ),
          ],
        );

    Widget child;
    switch (card.kind) {
      case LinkCardKind.ugc:
        child = row(cover(card.cover), [sub(card.desc1!)]);
      case LinkCardKind.itemNull:
        child = Text.rich(
          TextSpan(
            children: [
              WidgetSpan(
                alignment: .bottom,
                child: Icon(Icons.error, size: 18, color: colorScheme.outline),
              ),
              TextSpan(text: ' ${card.title}(${card.oid})'),
            ],
          ),
        );
      case LinkCardKind.common:
        child = row(cover(card.cover), titleLines: 1, [
          if (card.desc1 != null) sub(card.desc1!),
          if (card.desc2 != null) sub(card.desc2!),
        ]);
      case LinkCardKind.live:
        child = row(
          Stack(
            clipBehavior: .none,
            children: [
              cover(card.cover),
              PBadge(
                top: 6,
                right: 6,
                text: card.liveOn ? '直播中' : '直播结束',
                type: card.liveOn ? .primary : .gray,
              ),
            ],
          ),
          titleLines: 1,
          [
            if (card.desc1 != null) sub(card.desc1!),
            if (card.desc2 != null) sub(card.desc2!),
          ],
        );
      case LinkCardKind.opus:
        child = row(cover(card.cover), [
          sub('${card.authorName} · ${card.viewCount ?? 0}阅读'),
        ]);
      case LinkCardKind.vote:
        child = row(
          Container(
            decoration: BoxDecoration(
              borderRadius: const .all(.circular(6)),
              color: colorScheme.secondaryContainer,
            ),
            width: 70,
            height: 50,
            alignment: .center,
            child: Icon(
              Icons.bar_chart_rounded,
              color: colorScheme.onSurfaceVariant,
            ),
          ),
          [sub('${card.joinNum}人参与')],
        );
      case LinkCardKind.music:
        child = row(cover(card.cover), [
          if (card.desc1 != null) sub(card.desc1!),
        ]);
      case LinkCardKind.goods:
        child = Column(
          children: card.goods.map((e) {
            Widget child = SizedBox(
              height: 65,
              child: Row(
                spacing: 10,
                children: [
                  cover(e.cover),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: .start,
                      children: [
                        Expanded(
                          child: Text(
                            e.name!,
                            maxLines: 1,
                            overflow: .ellipsis,
                          ),
                        ),
                        if (e.brief?.isNotEmpty == true) sub(e.brief!),
                        if (e.price?.isNotEmpty == true) sub('${e.price!}起'),
                      ],
                    ),
                  ),
                ],
              ),
            );
            if (e.jumpUrl?.isNotEmpty ?? false) {
              return GestureDetector(
                onTap: () => PiliScheme.routePushFromUrl(e.jumpUrl!),
                child: child,
              );
            }
            return child;
          }).toList(),
        );
      case LinkCardKind.eva3Video:
        Widget leading = cover(card.cover);
        if (card.badge != null) {
          leading = Stack(
            clipBehavior: .none,
            children: [
              leading,
              PBadge(right: 4, bottom: 4, type: .gray, text: card.badge),
            ],
          );
        }
        child = row(leading, [
          if (card.statTexts.isNotEmpty) sub(card.statTexts.join('    ')),
        ]);
      case LinkCardKind.eva3Opus:
        final meta = [
          ?card.badge,
          if (card.authorName != null) 'UP: ${card.authorName!}',
          ?card.view,
          ?card.reply,
        ];
        child = Row(
          spacing: 10,
          children: [
            if (card.cover != null) cover(card.cover),
            Expanded(
              child: Column(
                crossAxisAlignment: .start,
                children: [
                  Expanded(
                    child: Text(card.title!, maxLines: 2, overflow: .ellipsis),
                  ),
                  if (card.desc1 != null) sub(card.desc1!),
                  sub(meta.join(' ')),
                ],
              ),
            ),
          ],
        );
      case LinkCardKind.eva3User:
        child = Row(
          spacing: 10,
          children: [
            NetworkImgLayer(
              width: 48,
              height: 48,
              type: .avatar,
              src: card.cover,
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: .start,
                children: [
                  Text(card.title!, maxLines: 1, overflow: .ellipsis),
                  sub('${card.desc1 ?? ''}   ${card.desc2 ?? ''}'),
                  if (card.desc3 != null) sub(card.desc3!),
                ],
              ),
            ),
          ],
        );
      case LinkCardKind.eva3Toy:
        child = row(cover(card.cover, width: 65), titleLines: 1, [
          sub('${card.desc1 ?? ''}   ${card.desc2 ?? ''}'),
        ]);
      case LinkCardKind.eva3Vote:
        child = Row(
          spacing: 10,
          children: [
            Container(
              decoration: BoxDecoration(
                color: colorScheme.surface,
                borderRadius: const .all(.circular(8)),
              ),
              width: 60,
              height: 42,
              child: Icon(
                Icons.bar_chart_rounded,
                color: colorScheme.onSurfaceVariant,
              ),
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: .start,
                children: [
                  Text(card.title!, maxLines: 1, overflow: .ellipsis),
                  sub('${NumUtils.numFormat(card.joinText)}人参与'),
                ],
              ),
            ),
          ],
        );
      case LinkCardKind.eva3Comment:
        child = Text('${card.title}:\n${card.desc1}');
      case LinkCardKind.unknown:
        throw UnimplementedError('\ncard type: ${card.cardType}');
    }
    child = Padding(
      padding: const .all(8),
      child: SizedBox(height: card.fixedHeight ? 65 : null, child: child),
    );
    if (card.kind != LinkCardKind.itemNull && card.kind != LinkCardKind.goods) {
      final tap = card.tap;
      child = InkWell(
        onTap: tap == null ? () {} : () => _onTap(tap),
        borderRadius: const .all(.circular(8)),
        child: child,
      );
    }
    return Material(
      color: colorScheme.onInverseSurface,
      borderRadius: const .all(.circular(8)),
      child: child,
    );
  }

  Widget _pic(BuildContext context, ArticleBlock element) {
    final pics = element.pics;
    if (pics.length != 1) {
      return ImageGridView(
        picArr: pics
            .map(
              (e) => ImageModel(
                width: e.width,
                height: e.height,
                url: e.url,
              ),
            )
            .toList(),
      );
    }
    final pic = pics.first;
    double? width = pic.width == null ? null : math.min(maxWidth, pic.width!);
    final height = width == null || pic.height == null
        ? null
        : width * pic.height! / pic.width!;
    width ??= maxWidth;
    // 老专栏 ops 里的卡片图：整张可点去对应的专栏 / 视频 / 投票。
    if (element.tap case final tap?) {
      return GestureDetector(
        onTap: () => _onTap(tap),
        child: ClipRRect(
          borderRadius: common_style.Style.mdRadius,
          child: CachedNetworkImage(
            width: width,
            height: height,
            gaplessPlayback: true,
            memCacheWidth: width.cacheSize(context),
            imageUrl: ImageUtils.thumbnailUrl(pic.url, 60),
            placeholder: (_, _) => const SizedBox.shrink(),
          ),
        ),
      );
    }
    Widget child = CachedNetworkImage(
      width: width,
      height: height,
      gaplessPlayback: true,
      memCacheWidth: width.cacheSize(context),
      imageUrl: ImageUtils.thumbnailUrl(pic.url, 60),
      fadeInDuration: const Duration(milliseconds: 120),
      fadeOutDuration: const Duration(milliseconds: 120),
      placeholder: (_, _) => Image.asset(Assets.loading),
    );
    if (!pic.isLongPic) {
      child = fromHero(tag: '${pic.url}$hashCode', child: child);
    }
    final images = this.images();
    final index = images.indexWhere((e) => e.url == pic.url);
    return GestureDetector(
      // 老专栏（HTML / ops）的图不在浏览列表里，同基线单张打开。
      onTap: () => index < 0
          ? PageUtils.imageView(
              imgList: [SourceModel(url: pic.url)],
              quality: 60,
            )
          : PageUtils.imageView(
              imgList: images,
              initialPage: index,
              quality: 60,
              tag: hashCode.toString(),
            ),
      child: child,
    );
  }

  @override
  Widget build(BuildContext context) {
    // if (kDebugMode) debugPrint('opusContent');
    if (opus.isEmpty) {
      return const SliverToBoxAdapter();
    }

    final colorScheme = ColorScheme.of(context);
    late final isDarkMode = colorScheme.isDark;
    final colorFilter = _ColorFilter(colorScheme.surface.toARGB32());

    late final highlight = Highlight()..registerLanguages(builtinAllLanguages);

    InlineSpan node(ArticleNode item, {bool isQuote = false}) => _node2Widget(
      item: item,
      isQuote: isQuote,
      colorScheme: colorScheme,
      colorFilter: colorFilter,
    );

    return SliverListExt.separated(
      reverse: reverse,
      itemCount: opus.length,
      itemBuilder: (context, index) {
        final element = opus[index];
        try {
          switch (element.kind) {
            case ArticleBlockKind.text || ArticleBlockKind.quote:
              final isQuote = element.kind == ArticleBlockKind.quote;
              Widget widget = Text.rich(
                textAlign: switch (element.align) {
                  1 => .center,
                  2 => .end,
                  _ => null,
                },
                TextSpan(
                  children: [for (final item in element.nodes) node(item)],
                ),
              );
              if (isQuote) {
                widget = Container(
                  padding: const .only(left: 8, top: 4, right: 4, bottom: 4),
                  decoration: BoxDecoration(
                    border: Border(
                      left: BorderSide(
                        color: colorScheme.outlineVariant,
                        width: 4,
                      ),
                    ),
                    borderRadius: const .all(Radius.circular(6)),
                    color: colorScheme.onInverseSurface,
                  ),
                  child: widget,
                );
              }
              return widget;
            case ArticleBlockKind.pic when element.pics.isNotEmpty:
              return _pic(context, element);
            case ArticleBlockKind.line:
              if (element.pics.firstOrNull case final pic?) {
                return CachedNetworkImage(
                  fit: .contain,
                  height: pic.height,
                  width: maxWidth,
                  gaplessPlayback: true,
                  memCacheWidth: maxWidth.cacheSize(context),
                  imageUrl: ImageUtils.thumbnailUrl(pic.url),
                  placeholder: (_, _) => const SizedBox.shrink(),
                );
              } else {
                return const Divider();
              }
            case ArticleBlockKind.list when element.listItems.isNotEmpty:
              final items = element.listItems;
              return Text.rich(
                TextSpan(
                  children: items.mapIndexed((i, e) {
                    return TextSpan(
                      children: [
                        const WidgetSpan(
                          child: Icon(MdiIcons.circleMedium),
                          alignment: .middle,
                        ),
                        for (final item in e.nodes)
                          element.listPlain
                              ? _plainListNode(item, colorScheme, colorFilter)
                              : node(item),
                        if (i < items.length - 1) const TextSpan(text: '\n'),
                      ],
                    );
                  }).toList(),
                ),
              );
            case ArticleBlockKind.linkCard when element.linkCard != null:
              return _linkCard(colorScheme, element.linkCard!);
            case ArticleBlockKind.code when element.code != null:
              final code = element.code!;
              final renderer = TextSpanRenderer(
                null,
                isDarkMode ? githubDarkTheme : githubTheme,
              );
              highlight
                  .highlightAuto(code.content, code.languages)
                  .render(renderer);
              return Container(
                padding: const .all(12),
                decoration: BoxDecoration(
                  borderRadius: const .all(.circular(8)),
                  color: colorScheme.onInverseSurface,
                ),
                width: .infinity,
                child: Text.rich(renderer.span!),
              );
            case ArticleBlockKind.heading when element.nodes.isNotEmpty:
              return Text.rich(
                TextSpan(
                  children: [for (final item in element.nodes) node(item)],
                ),
              );
            default:
              if (kDebugMode) debugPrint('unknown type ${element.paraType}');
              final words = element.nodes
                  .where((e) => e.kind == ArticleNodeKind.word)
                  .toList();
              if (words.isNotEmpty) {
                return Text.rich(
                  textAlign: element.align == 1 ? .center : null,
                  TextSpan(
                    children: [
                      for (final item in words)
                        _getSpan(item, colorFilter: colorFilter),
                    ],
                  ),
                );
              }

              return Text(
                '不支持的类型 (${element.paraType})',
                style: const TextStyle(
                  fontWeight: .bold,
                  color: Colors.red,
                ),
              );
          }
        } catch (e, s) {
          return Text(
            '错误的类型 $e${kDebugMode ? '\n$s' : ''}',
            style: const TextStyle(
              fontWeight: .bold,
              color: Colors.red,
            ),
          );
        }
      },
      separatorBuilder: (context, index) => const SizedBox(height: 10),
    );
  }

  /// `items` 形态的列表：文字照常，富文本只画文字 + 链接（同基线）。
  static InlineSpan _plainListNode(
    ArticleNode item,
    ColorScheme colorScheme,
    _ColorFilter colorFilter,
  ) {
    if (item.kind == ArticleNodeKind.word) {
      return _getSpan(item, colorFilter: colorFilter);
    }
    final jumpUrl = item.jumpUrl;
    final hasUrl = jumpUrl != null && jumpUrl.isNotEmpty;
    return TextSpan(
      text: '${hasUrl ? '\u{1F517}' : ''}${item.text}',
      recognizer: hasUrl
          ? (NoDeadlineTapGestureRecognizer()
              ..onTap = () => PiliScheme.routePushFromUrl(jumpUrl))
          : null,
      style: hasUrl ? TextStyle(color: colorScheme.primary) : null,
    );
  }
}

/// 作者指定的文字颜色能不能用（对比度判定在 Rust），按颜色缓存。
class _ColorFilter {
  _ColorFilter(this.surface);

  final int surface;
  final Map<int, bool> _cache = {};

  bool readable(int color) => _cache[color] ??= articleColorReadable(
    color: color,
    surface: surface,
  );
}

Widget moduleBlockedItem(
  BuildContext context,
  ColorScheme colorScheme,
  ModuleBlocked moduleBlocked,
) {
  late final isDarkMode = colorScheme.isDark;

  BoxDecoration? bgImg(double width) {
    return moduleBlocked.bgImg == null
        ? null
        : BoxDecoration(
            borderRadius: const .all(.circular(6)),
            border: .all(
              width: 0.8,
              color: isDarkMode
                  ? colorScheme.surfaceContainerHighest
                  : colorScheme.surfaceContainerHigh,
            ),
            image: DecorationImage(
              fit: .fill,
              image: ResizeImage(
                CachedNetworkImageProvider(
                  ImageUtils.thumbnailUrl(
                    isDarkMode
                        ? moduleBlocked.bgImg!.imgDark
                        : moduleBlocked.bgImg!.imgDay,
                  ),
                ),
                width: width.cacheSize(context),
              ),
            ),
          );
  }

  Widget icon(double width) {
    return CachedNetworkImage(
      width: width,
      memCacheWidth: width.cacheSize(context),
      fit: .contain,
      gaplessPlayback: true,
      imageUrl: ImageUtils.thumbnailUrl(
        isDarkMode ? moduleBlocked.icon!.imgDark : moduleBlocked.icon!.imgDay,
      ),
      placeholder: (_, _) => const SizedBox.shrink(),
    );
  }

  Widget btn(
    BuildContext context, {
    OutlinedBorder? shape,
    VisualDensity? visualDensity,
    EdgeInsetsGeometry? padding,
  }) {
    return FilledButton.tonal(
      style: FilledButton.styleFrom(
        tapTargetSize: .shrinkWrap,
        visualDensity: visualDensity,
        shape: shape,
        padding: padding,
        foregroundColor: Colors.white,
        backgroundColor: colorScheme.btnColor,
      ),
      onPressed: () {
        if (moduleBlocked.button!.jumpUrl?.isNotEmpty == true) {
          PiliScheme.routePushFromUrl(moduleBlocked.button!.jumpUrl!);
        }
      },
      child: Row(
        mainAxisSize: .min,
        children: [
          if (moduleBlocked.button!.icon?.isNotEmpty == true)
            CachedNetworkImage(
              height: 16,
              color: Colors.white,
              gaplessPlayback: true,
              memCacheHeight: 16.cacheSize(context),
              placeholder: (_, _) => const SizedBox.shrink(),
              imageUrl: ImageUtils.safeThumbnailUrl(moduleBlocked.button!.icon),
            ),
          Text(moduleBlocked.button!.text ?? ''),
        ],
      ),
    );
  }

  if (moduleBlocked.blockedType == 1) {
    return Align(
      alignment: .centerLeft,
      child: LayoutBuilder(
        builder: (context, constraints) {
          var maxWidth = constraints.maxWidth;
          maxWidth = maxWidth <= 255 ? maxWidth : math.min(400, maxWidth * 0.8);
          return Container(
            width: maxWidth,
            height: maxWidth,
            decoration: bgImg(maxWidth),
            padding: const .all(12),
            child: Column(
              mainAxisAlignment: .center,
              children: [
                if (moduleBlocked.icon != null)
                  icon(math.max(40, maxWidth / 7)),
                if (moduleBlocked.hintMessage?.isNotEmpty == true) ...[
                  const SizedBox(height: 5),
                  Text(
                    moduleBlocked.hintMessage!,
                    textAlign: .center,
                    style: TextStyle(color: colorScheme.outline),
                  ),
                ],
                if (moduleBlocked.button != null) ...[
                  const SizedBox(height: 8),
                  btn(
                    context,
                    visualDensity: const VisualDensity(vertical: -2.5),
                  ),
                ],
              ],
            ),
          );
        },
      ),
    );
  }
  return LayoutBuilder(
    builder: (context, constraints) {
      return Container(
        decoration: bgImg(constraints.maxWidth),
        padding: const .all(12),
        child: Row(
          spacing: 8,
          children: [
            if (moduleBlocked.icon != null) icon(42),
            Expanded(
              child: Column(
                spacing: 2,
                mainAxisSize: .min,
                crossAxisAlignment: .start,
                children: [
                  if (moduleBlocked.title?.isNotEmpty == true)
                    Text(moduleBlocked.title!),
                  if (moduleBlocked.hintMessage?.isNotEmpty == true)
                    Text(
                      moduleBlocked.hintMessage!,
                      style: TextStyle(
                        fontSize: 13,
                        color: colorScheme.outline,
                      ),
                    ),
                ],
              ),
            ),
            if (moduleBlocked.button != null)
              btn(
                context,
                visualDensity: const VisualDensity(
                  vertical: -3,
                  horizontal: -4,
                ),
                shape: const RoundedRectangleBorder(
                  borderRadius: .all(.circular(6)),
                ),
                padding: const .symmetric(horizontal: 10),
              ),
          ],
        ),
      );
    },
  );
}

Widget opusCollection(ColorScheme colorScheme, OpusCollectionData item) {
  return Padding(
    padding: const .only(bottom: 10),
    child: Material(
      borderRadius: const .all(.circular(8)),
      color: colorScheme.onInverseSurface,
      child: InkWell(
        borderRadius: const .all(.circular(8)),
        onTap: () => Get.toNamed(
          '/articleList',
          parameters: {'id': '${item.id}'},
        ),
        child: Padding(
          padding: const .all(10),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  mainAxisSize: .min,
                  crossAxisAlignment: .start,
                  children: [
                    Text(item.title!),
                    Text.rich(
                      TextSpan(
                        children: [
                          WidgetSpan(
                            alignment: .middle,
                            child: Icon(
                              size: 18,
                              Icons.article_outlined,
                              color: colorScheme.outline,
                            ),
                          ),
                          TextSpan(
                            text: '${item.name} · ${item.count}',
                            style: TextStyle(
                              fontSize: 13,
                              color: colorScheme.outline,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
              Icon(
                Icons.keyboard_arrow_right,
                color: colorScheme.outline,
              ),
            ],
          ),
        ),
      ),
    ),
  );
}
