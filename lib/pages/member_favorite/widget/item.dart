import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/image/image_save.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/services/rust/rust_space.dart'
    show SpaceFavItemKind, SpaceFavItemOpen, spaceFavItemKind, spaceFavItemOpen;
import 'package:kilikili/services/rust/rust_user.dart' show SubItem;
import 'package:kilikili/pages/subscription_detail/view.dart';
import 'package:kilikili/utils/bili_utils.dart';
import 'package:kilikili/utils/num_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:kilikili/utils/utils.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class MemberFavItem extends StatelessWidget {
  const MemberFavItem({super.key, required this.item, this.onDelete});

  final SubItem item;
  final ValueChanged<bool?>? onDelete;

  @override
  Widget build(BuildContext context) {
    void onLongPress() => imageSaveDialog(title: item.title, cover: item.cover);
    // 哪一类、点开去哪在 Rust（`bili_domain::space_rules`，#465）。
    final kind = spaceFavItemKind(kind: item.kind);
    final info = switch (kind) {
      SpaceFavItemKind.folder =>
        '${item.mediaCount}个内容 · ${BiliUtils.isPublicFavText(item.attr)}',
      SpaceFavItemKind.subFolder => '${item.mediaCount}个内容 · ${item.upperName}',
      SpaceFavItemKind.season =>
        '${item.mediaCount}个视频 · ${NumUtils.numFormat(item.viewCount)}播放',
      SpaceFavItemKind.other => '${item.mediaCount}个内容',
    };
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      child: CoverScrimCard(
        cover: item.cover,
        title: item.title ?? '',
        upName: kind == SpaceFavItemKind.season ? item.upperName : null,
        coverOverlays: [
          if (kind == SpaceFavItemKind.season)
            const PBadge(right: 6, top: 6, text: '合集')
          else if (kind == SpaceFavItemKind.subFolder)
            const PBadge(right: 6, top: 6, text: '收藏夹'),
        ],
        metaBuilder: (context, colors) => [
          Flexible(
            child: Text(
              info,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(fontSize: 11, color: colors.subtitle),
            ),
          ),
        ],
        onTap: () async {
          switch (spaceFavItemOpen(kind: item.kind, state: item.state)) {
            case SpaceFavItemOpen.none:
              return;
            case SpaceFavItemOpen.favDetail:
              final isDeleted = await Get.toNamed(
                '/favDetail',
                parameters: {
                  'mediaId': item.id.toString(),
                  'heroTag': Utils.makeHeroTag(item.id),
                },
              );
              onDelete?.call(isDeleted);
            case SpaceFavItemOpen.subDetail:
              SubDetailPage.toSubDetailPage(item.id!, subInfo: item);
          }
        },
        onLongPress: onLongPress,
        onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
      ),
    );
  }
}
