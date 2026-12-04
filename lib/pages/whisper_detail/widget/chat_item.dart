import 'dart:math' as math;

import 'package:kilikili/common/style.dart';
import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/emote_tooltip.dart';
import 'package:kilikili/common/widgets/gesture/tap_gesture_recognizer.dart';
import 'package:kilikili/common/widgets/image/network_img_layer.dart';
import 'package:kilikili/common/widgets/image_viewer/hero.dart';
import 'package:kilikili/common/widgets/selection_text.dart';
import 'package:kilikili/http/search.dart';
import 'package:kilikili/services/rust/rust_im.dart';
import 'package:kilikili/models/common/image_preview_type.dart';
import 'package:kilikili/pages/article/view.dart';
import 'package:kilikili/utils/app_scheme.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/extension/num_ext.dart';
import 'package:kilikili/utils/image_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:cached_network_image_ce/cached_network_image.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:material_ui/material_ui.dart';

class ChatItem extends StatelessWidget {
  const ChatItem({
    super.key,
    required this.item,
    required this.onLongPress,
    required this.onSecondaryTapUp,
    required this.isOwner,
  });

  final ImMessage item;
  final VoidCallback onLongPress;
  final GestureTapUpCallback? onSecondaryTapUp;
  final bool isOwner;

  // 消息来源
  // enum MsgSource {
  //     EN_MSG_SOURCE_AUTOREPLY_BY_FOLLOWED    = 8;  //
  //     EN_MSG_SOURCE_AUTOREPLY_BY_RECEIVE_MSG = 9;  //
  //     EN_MSG_SOURCE_AUTOREPLY_BY_KEYWORDS    = 10; //
  //     EN_MSG_SOURCE_AUTOREPLY_BY_VOYAGE      = 11; //
  // };
  @override
  Widget build(BuildContext context) {
    final kind = item.kind;
    // final isRevoke = kind == ImMsgKind.drawBack; // 撤回消息
    // if (isRevoke) {
    //   return const SizedBox.shrink();
    // }

    late final ThemeData theme = Theme.of(context);
    late final Color textColor = isOwner
        ? theme.colorScheme.onSecondaryContainer
        : theme.colorScheme.onSurface;
    Widget child = messageContent(
      context: context,
      theme: theme,
      textColor: textColor,
    );

    // 这几种不画成气泡，占整行。
    const systemKinds = {
      ImMsgKind.videoCard,
      ImMsgKind.tipMessage,
      ImMsgKind.notifyMsg,
      ImMsgKind.pictureCard,
      ImMsgKind.unnamed16,
    };
    final isSystem = systemKinds.contains(kind);

    if (!isSystem) {
      final isPic = kind == ImMsgKind.picture; // 图片与自定义表情
      child = Row(
        mainAxisAlignment: isOwner ? .end : .start,
        children: [
          Container(
            constraints: const BoxConstraints(maxWidth: 300.0),
            decoration: BoxDecoration(
              color: isOwner
                  ? theme.colorScheme.secondaryContainer
                  : theme.colorScheme.onInverseSurface,
              borderRadius: isOwner
                  ? const .only(
                      topLeft: .circular(16),
                      topRight: .circular(16),
                      bottomLeft: .circular(16),
                      bottomRight: .circular(6),
                    )
                  : const .only(
                      topLeft: .circular(16),
                      topRight: .circular(16),
                      bottomLeft: .circular(6),
                      bottomRight: .circular(16),
                    ),
            ),
            padding: isPic
                ? const .only(top: 8, bottom: 6, left: 8, right: 8)
                : const .only(top: 8, bottom: 6, left: 12, right: 12),
            child: Column(
              crossAxisAlignment: isOwner ? .end : .start,
              children: [
                child,
                isPic ? const SizedBox(height: 7) : const SizedBox(height: 2),
                if (item.msgStatus == 1)
                  Text(
                    '  已撤回',
                    style: theme.textTheme.labelSmall!.copyWith(
                      color: theme.colorScheme.onErrorContainer,
                    ),
                  ),
                if (item.msgSource >= 8 && item.msgSource <= 11) ...[
                  Divider(
                    height: 10,
                    thickness: 1,
                    color: theme.colorScheme.outline.withValues(alpha: 0.2),
                  ),
                  Text(
                    '此条消息为自动回复',
                    style: theme.textTheme.labelMedium!.copyWith(
                      color: theme.colorScheme.outline,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      );
    }

    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 6, bottom: 18),
          child: Text(
            DateFormatUtils.chatFormat(item.timestamp),
            textAlign: TextAlign.center,
            style: TextStyle(color: theme.colorScheme.outline),
          ),
        ),
        GestureDetector(
          behavior: .opaque,
          onLongPress: onLongPress,
          onSecondaryTapUp: onSecondaryTapUp,
          child: child,
        ),
      ],
    );
  }

  Widget messageContent({
    required BuildContext context,
    required ThemeData theme,
    required Color textColor,
  }) {
    // 内容的解析、失效判定、类型名与「点开去哪」都在 Rust
    // （`bili_domain::im_content`，issue #550），这里只按结果画。
    final body = item.body;
    if (body.fallback) {
      return def(textColor, err: body.error);
    }
    // 没有 default：协议加一种新消息时，这个 switch 会在编译期缺分支。
    switch (item.kind) {
      case ImMsgKind.notifyMsg:
        return msgTypeNotifyMsg_10(theme, body.notify!);
      case ImMsgKind.pictureCard:
        return msgTypePictureCard_13(body.pictureCard!);
      case ImMsgKind.tipMessage:
        return msgTypeTipMessage_18(theme, body.tip!);
      case ImMsgKind.text:
        return msgTypeText_1(theme, segments: body.text, textColor: textColor);
      case ImMsgKind.picture:
        return msgTypePic_2(body.picture!);
      case ImMsgKind.shareV2:
        return msgTypeShareV2_7(body.card!, textColor);
      case ImMsgKind.videoCard:
        return msgTypeVideoCard_11(theme, body.card!, textColor);
      case ImMsgKind.articleCard:
        return msgTypeArticleCard_12(body.card!, textColor);
      case ImMsgKind.commonShareCard:
        return msgTypeCommonShareCard_14(body.card!, textColor);
      case ImMsgKind.unnamed16:
        return msgType_16(theme, body.multiCard!, textColor);
      case ImMsgKind.drawBack:
      case ImMsgKind.unsupported:
        return def(textColor);
    }
  }

  /// 按 Rust 给的去向分发。宿主只负责调对应的页面。
  static Future<void> openTarget(ImMsgTarget target) async {
    switch (target.kind) {
      case ImMsgTargetKind.none:
        return;
      case ImMsgTargetKind.video:
        final bvid = target.bvid;
        if (bvid == null) {
          // 基线分享 V2 视频卡 aid 与 bvid 都缺时也只是提示一下。
          SmartDialog.showToast('null');
          return;
        }
        try {
          SmartDialog.showLoading();
          final res = await SearchHttp.ab2cWithDimension(bvid: bvid);
          final cid = res?.cid;
          SmartDialog.dismiss();
          if (cid != null) {
            PageUtils.toVideoPage(
              aid: target.aid,
              bvid: bvid,
              cid: cid,
              cover: target.cover,
              dimension: res!.dimension,
            );
          }
        } catch (err) {
          SmartDialog.dismiss();
          SmartDialog.showToast(err.toString());
        }
      case ImMsgTargetKind.dynamicId:
        PageUtils.pushDynFromId(id: target.id);
      case ImMsgTargetKind.dynamicRid:
        PageUtils.pushDynFromId(rid: target.id);
      case ImMsgTargetKind.article:
        ArticlePage.toArticlePage(id: target.id!, type: .read);
      case ImMsgTargetKind.pgc:
        PageUtils.viewPgc(epId: target.numId);
      case ImMsgTargetKind.liveRoom:
        PageUtils.toLiveRoom(target.numId);
      case ImMsgTargetKind.scheme:
        PiliScheme.routePushFromUrl(target.url!);
      case ImMsgTargetKind.web:
        SmartDialog.showToast('未匹配到 BV 号');
        PageUtils.handleWebview(target.url!);
      case ImMsgTargetKind.image:
        PageUtils.imageView(imgList: [SourceModel(url: target.url!)]);
      case ImMsgTargetKind.unsupportedShare:
        SmartDialog.showToast('unsupported source type: ${target.source}');
    }
  }

  Widget msgTypeCommonShareCard_14(ImMsgCard card, Color textColor) {
    return GestureDetector(
      behavior: .opaque,
      onTap: () => openTarget(card.target),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          NetworkImgLayer(
            width: 220,
            height: 123.75,
            src: card.cover,
          ),
          const SizedBox(height: 6),
          Text(
            card.title ?? "",
            style: TextStyle(
              letterSpacing: 0.6,
              height: 1.5,
              color: textColor,
              fontWeight: FontWeight.bold,
            ),
          ),
          const SizedBox(height: 1),
          Text(
            card.subtitle ?? '',
            style: TextStyle(
              letterSpacing: 0.6,
              height: 1.5,
              color: textColor.withValues(alpha: 0.6),
              fontSize: 12,
            ),
          ),
        ],
      ),
    );
  }

  Widget msgTypeArticleCard_12(ImMsgCard card, Color textColor) {
    return GestureDetector(
      behavior: .opaque,
      onTap: () => openTarget(card.target),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (card.covers.isNotEmpty) ...[
            Row(
              children: [
                for (final url in card.covers)
                  NetworkImgLayer(
                    width: 130,
                    height: 73.125,
                    src: url,
                  ),
              ],
            ),
            const SizedBox(height: 6),
          ],
          if (card.title case final String title)
            Text(
              title,
              style: TextStyle(
                letterSpacing: 0.6,
                height: 1.5,
                color: textColor,
                fontWeight: FontWeight.bold,
              ),
            ),
          if (card.summary case final String summary) ...[
            const SizedBox(height: 1),
            Text(
              summary,
              style: TextStyle(
                letterSpacing: 0.6,
                height: 1.5,
                color: textColor.withValues(alpha: 0.6),
                fontSize: 12,
                overflow: TextOverflow.ellipsis,
              ),
              maxLines: 2,
            ),
          ],
        ],
      ),
    );
  }

  Widget msgType_16(ThemeData theme, ImMsgMultiCard card, Color textColor) {
    return Center(
      child: Container(
        constraints: const BoxConstraints(maxWidth: 400),
        decoration: BoxDecoration(
          color: theme.colorScheme.onInverseSurface,
          borderRadius: const BorderRadius.all(Radius.circular(16)),
        ),
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 6,
          children: [
            Text(
              card.mainTitle,
              style: TextStyle(
                letterSpacing: 0.6,
                height: 1.5,
                color: textColor,
                fontWeight: FontWeight.bold,
              ),
            ),
            for (final i in card.subCards)
              GestureDetector(
                onTap: () => openTarget(i.target),
                child: Row(
                  spacing: 6,
                  children: [
                    NetworkImgLayer(
                      width: 130,
                      height: 73.125,
                      src: i.cover,
                    ),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            i.field1,
                            maxLines: 2,
                            style: TextStyle(
                              letterSpacing: 0.6,
                              height: 1.5,
                              color: textColor,
                              fontWeight: FontWeight.bold,
                            ),
                          ),
                          Text(
                            i.field2,
                            style: TextStyle(
                              letterSpacing: 0.6,
                              height: 1.5,
                              color: textColor.withValues(alpha: 0.6),
                              fontSize: 12,
                            ),
                          ),
                          Text(
                            i.field3,
                            style: TextStyle(
                              letterSpacing: 0.6,
                              height: 1.5,
                              color: textColor.withValues(alpha: 0.6),
                              fontSize: 12,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }

  Widget msgTypeVideoCard_11(ThemeData theme, ImMsgCard card, Color textColor) {
    return Center(
      child: Container(
        constraints: const BoxConstraints(maxWidth: 400.0),
        decoration: BoxDecoration(
          borderRadius: Style.mdRadius,
          color: theme.colorScheme.onInverseSurface,
        ),
        child: LayoutBuilder(
          builder: (_, constrains) {
            return GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () => openTarget(card.target),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Stack(
                    clipBehavior: Clip.none,
                    children: [
                      NetworkImgLayer(
                        width: constrains.maxWidth,
                        height: constrains.maxWidth / Style.aspectRatio16x9,
                        src: card.cover,
                        borderRadius: const .vertical(top: Style.imgRadius),
                      ),
                      PBadge(
                        left: 6,
                        bottom: 6,
                        type: .gray,
                        text: card.invalid ? '--:--' : card.duration,
                      ),
                    ],
                  ),
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 8,
                    ),
                    child: Text(
                      card.invalid ? '内容已失效' : card.title ?? '',
                      style: TextStyle(
                        letterSpacing: 0.6,
                        height: 1.5,
                        color: textColor,
                        fontWeight: FontWeight.bold,
                      ),
                    ),
                  ),
                  if (card.attach.isNotEmpty)
                    Container(
                      margin: const .fromLTRB(12, 0, 12, 8),
                      padding: const .symmetric(horizontal: 11, vertical: 3.5),
                      decoration: BoxDecoration(
                        color: theme.colorScheme.surface,
                        borderRadius: const .all(.circular(6)),
                      ),
                      child: msgTypeText_1(
                        theme,
                        segments: card.attach,
                        textColor: textColor,
                      ),
                    ),
                ],
              ),
            );
          },
        ),
      ),
    );
  }

  Widget msgTypeShareV2_7(ImMsgCard card, Color textColor) {
    return GestureDetector(
      onTap: () => openTarget(card.target),
      behavior: .opaque,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          NetworkImgLayer(
            width: 220,
            height: 123.75,
            src: card.cover,
          ),
          const SizedBox(height: 6),
          Text(
            card.title ?? "",
            style: TextStyle(
              letterSpacing: 0.6,
              height: 1.5,
              color: textColor,
              fontWeight: FontWeight.bold,
            ),
          ),
          if (card.headline case final String headline) ...[
            const SizedBox(height: 1),
            Text(
              headline,
              style: TextStyle(
                letterSpacing: 0.6,
                height: 1.5,
                color: textColor,
                fontWeight: FontWeight.bold,
              ),
            ),
          ],
          if (card.subtitle case final String subtitle) ...[
            const SizedBox(height: 1),
            Text(
              subtitle,
              style: TextStyle(
                letterSpacing: 0.6,
                height: 1.5,
                color: textColor.withValues(alpha: 0.6),
                fontSize: 12,
              ),
            ),
          ],
        ],
      ),
    );
  }

  Widget msgTypePic_2(ImMsgPicture pic) {
    final url = pic.url;
    final width = math.min(220.0, pic.width);
    final ratio = pic.height / pic.width;
    Widget child = NetworkImgLayer(
      width: width,
      height: width * ratio,
      src: url,
    );
    if (ratio <= Style.imgMaxRatio) {
      child = fromHero(
        tag: url,
        child: child,
      );
    }
    return GestureDetector(
      onTap: () => openTarget(pic.target),
      child: child,
    );
  }

  Widget msgTypeTipMessage_18(ThemeData theme, String tip) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 10),
      child: Text(
        tip,
        textAlign: TextAlign.center,
        style: TextStyle(
          height: 1.5,
          letterSpacing: 0.6,
          color: theme.colorScheme.outline.withValues(alpha: 0.8),
        ),
      ),
    );
  }

  Widget msgTypeText_1(
    ThemeData theme, {
    required List<ImTextSegment> segments,
    required Color textColor,
  }) {
    final style = TextStyle(color: textColor, letterSpacing: 0.6, height: 1.5);
    final List<InlineSpan> children = [];
    for (final seg in segments) {
      switch (seg.kind) {
        case ImTextSegmentKind.plain:
          children.add(TextSpan(text: seg.text, style: style));
        case ImTextSegmentKind.emote:
          final size = seg.emoteSize * 22.0;
          final url = seg.emoteUrl!;
          children.add(
            WidgetSpan(
              rawText: seg.text,
              child: emoteTooltipBuilder(
                url: url,
                emote: seg.text,
                triggerMode: .tap,
                colorScheme: theme.colorScheme,
                child: NetworkImgLayer(
                  width: size,
                  height: size,
                  src: url,
                  type: .emote,
                ),
              ),
            ),
          );
        case ImTextSegmentKind.link:
          children.add(
            TextSpan(
              text: seg.text,
              style: style.copyWith(color: theme.colorScheme.primary),
              recognizer: NoDeadlineTapGestureRecognizer()
                ..onTap = () => PiliScheme.routePushFromUrl(seg.text),
            ),
          );
      }
    }
    return SelectionText.rich(TextSpan(children: children));
  }

  Widget msgTypeNotifyMsg_10(ThemeData theme, ImMsgNotify notify) {
    return Center(
      child: Container(
        constraints: const BoxConstraints(maxWidth: 400),
        decoration: BoxDecoration(
          color: theme.colorScheme.onInverseSurface,
          borderRadius: const BorderRadius.all(Radius.circular(16)),
        ),
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              notify.title,
              style: theme.textTheme.titleMedium!.copyWith(
                fontWeight: FontWeight.bold,
              ),
            ),
            Divider(color: theme.colorScheme.primary.withValues(alpha: 0.05)),
            if (notify.text case final String text) Text(text),
            if (notify.modules.isNotEmpty) ...[
              const SizedBox(height: 4),
              ...notify.modules.map(
                (e) => Row(
                  spacing: 10,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    SizedBox(
                      width: 80,
                      child: Text(
                        e.title,
                        style: TextStyle(color: theme.colorScheme.outline),
                      ),
                    ),
                    Expanded(child: Text(e.detail)),
                  ],
                ),
              ),
            ],
            for (final jump in notify.jumps) ...[
              Divider(color: theme.colorScheme.primary.withValues(alpha: 0.05)),
              GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: () => openTarget(jump.target),
                child: Text(jump.text ?? '查看详情'),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget msgTypePictureCard_13(ImMsgPictureCard card) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final maxWidth = math.max(400.0, constraints.maxWidth);
        Widget child = ClipRRect(
          borderRadius: Style.mdRadius,
          child: CachedNetworkImage(
            width: maxWidth,
            gaplessPlayback: true,
            memCacheWidth: maxWidth.cacheSize(context),
            imageUrl: ImageUtils.thumbnailUrl(card.picUrl),
            placeholder: (_, _) => const SizedBox.shrink(),
          ),
        );
        if (card.target.kind != ImMsgTargetKind.none) {
          child = GestureDetector(
            onTap: () => openTarget(card.target),
            child: child,
          );
        }
        return Align(
          alignment: Alignment.topCenter,
          child: SizedBox(
            width: maxWidth,
            child: child,
          ),
        );
      },
    );
  }

  Widget def(Color textColor, {err}) {
    return Text(
      '${item.content}${err != null ? '\n\ntype: ${item.kind.name}(${item.msgType})\nerr: $err' : ''}',
      style: TextStyle(
        letterSpacing: 0.6,
        height: 1.5,
        color: textColor,
        fontWeight: FontWeight.bold,
      ),
    );
  }
}
