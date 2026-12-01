import 'package:kilikili/common/widgets/emote_tooltip.dart';
import 'package:kilikili/common/widgets/gesture/tap_gesture_recognizer.dart';
import 'package:kilikili/common/widgets/image/network_img_layer.dart';
import 'package:kilikili/common/widgets/image_grid/image_grid_view.dart';
import 'package:kilikili/common/widgets/pendant_avatar.dart';
import 'package:kilikili/pages/dynamics/widgets/vote.dart';
import 'package:kilikili/rust/api/dyn_list.dart'
    show RepostItem, RepostNode, RepostNodeKind, RepostLinkIcon;
import 'package:kilikili/utils/app_scheme.dart';
import 'package:kilikili/utils/bili_utils.dart';
import 'package:kilikili/utils/extension/theme_ext.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:get/get_core/src/get_main.dart';
import 'package:get/get_navigation/src/extension_navigation.dart';
import 'package:material_ui/material_ui.dart';

class DynRepostItem extends StatelessWidget {
  const DynRepostItem({
    super.key,
    required this.item,
  });

  final RepostItem item;

  @override
  Widget build(BuildContext context) {
    // 挑模块（摘要优先、否则描述）与正文分类都在 Rust（`bili_api::dyn_list`）。
    final author = item.author;
    if (author == null) {
      return const SizedBox.shrink();
    }

    final colorScheme = ColorScheme.of(context);

    void pushMember() => Get.toNamed('/member?mid=${author.mid}');

    return Material(
      type: .transparency,
      child: InkWell(
        onTap: () => PageUtils.pushDynFromId(id: item.dynIdStr),
        child: Column(
          crossAxisAlignment: .start,
          children: [
            Padding(
              padding: const .symmetric(horizontal: 12, vertical: 10),
              child: Row(
                spacing: 12,
                crossAxisAlignment: .start,
                children: [
                  PendantAvatar(
                    author.face,
                    size: 34,
                    badgeSize: 14,
                    pendantImage: author.pendantImage,
                    vipStatus: author.vipStatus,
                    officialType: author.officialType,
                    onTap: pushMember,
                  ),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: .start,
                      children: [
                        GestureDetector(
                          behavior: .translucent,
                          onTap: pushMember,
                          child: Row(
                            mainAxisSize: .min,
                            spacing: 6,
                            children: [
                              Flexible(
                                child: Text(
                                  author.name,
                                  maxLines: 1,
                                  overflow: .ellipsis,
                                  style: TextStyle(
                                    color:
                                        ((author.vipStatus ?? 0) > 0 &&
                                            author.vipType == 2)
                                        ? colorScheme.vipColor
                                        : colorScheme.outline,
                                    fontSize: 13,
                                  ),
                                ),
                              ),
                              BiliUtils.levelPicture(
                                author.level,
                                isSeniorMember: author.isSeniorMember,
                                height: 11,
                              ),
                            ],
                          ),
                        ),
                        Text(
                          item.ptimeLabelText,
                          style: TextStyle(
                            fontSize: 11,
                            color: colorScheme.outline,
                          ),
                        ),
                        if (item.nodes.isNotEmpty) ...[
                          const SizedBox(height: 6),
                          Text.rich(
                            style: const TextStyle(height: 1.75),
                            TextSpan(
                              children: _buildNodes(
                                context,
                                colorScheme,
                                item.nodes,
                              ),
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ),
            ),
            Divider(
              indent: 60,
              endIndent: 15,
              height: 0.3,
              color: colorScheme.outline.withValues(alpha: 0.08),
            ),
          ],
        ),
      ),
    );
  }
}

List<InlineSpan> _buildNodes(
  BuildContext context,
  ColorScheme colorScheme,
  List<RepostNode> nodes,
) {
  final children = <InlineSpan>[];
  for (final e in nodes) {
    switch (e.kind) {
      case RepostNodeKind.emote:
        final size = e.emoteScale * 20.0;
        children.add(
          WidgetSpan(
            child: emoteTooltipBuilder(
              triggerMode: .tap,
              url: e.url,
              emote: e.text,
              colorScheme: colorScheme,
              child: NetworkImgLayer(
                src: e.url,
                width: size,
                height: size,
                type: .emote,
              ),
            ),
          ),
        );

      case RepostNodeKind.pics:
        children
          ..add(const TextSpan(text: '\n'))
          ..add(
            WidgetSpan(
              child: ImageGridView(
                picArr: e.pics
                    .map(
                      (p) => ImageModel(
                        url: p.src,
                        width: p.width.toInt(),
                        height: p.height.toInt(),
                      ),
                    )
                    .toList(),
              ),
            ),
          );

      case RepostNodeKind.vote:
        children
          ..add(
            WidgetSpan(
              alignment: .middle,
              child: Icon(
                size: 20,
                Icons.bar_chart_rounded,
                color: colorScheme.primary,
              ),
            ),
          )
          ..add(
            TextSpan(
              text: '投票：${e.text}',
              style: TextStyle(color: colorScheme.primary),
              recognizer: (NoDeadlineTapGestureRecognizer()
                ..onTap = () => showVoteDialog(context, e.voteId.toInt())),
            ),
          );

      case RepostNodeKind.link:
        switch (e.icon) {
          case RepostLinkIcon.url:
            children.add(
              WidgetSpan(
                alignment: .middle,
                child: Icon(
                  Icons.link,
                  size: 20,
                  color: colorScheme.primary,
                ),
              ),
            );
          case RepostLinkIcon.play:
            children.add(
              WidgetSpan(
                alignment: .middle,
                child: Icon(
                  Icons.play_circle_outline_outlined,
                  size: 16,
                  color: colorScheme.primary,
                ),
              ),
            );
          case RepostLinkIcon.none:
        }
        children.add(
          TextSpan(
            text: e.text,
            style: TextStyle(color: colorScheme.primary),
            recognizer: (NoDeadlineTapGestureRecognizer()
              ..onTap = () => PiliScheme.routePushFromUrl(e.url)),
          ),
        );

      case RepostNodeKind.text:
        children.add(TextSpan(text: e.text));
    }
  }
  return children;
}
