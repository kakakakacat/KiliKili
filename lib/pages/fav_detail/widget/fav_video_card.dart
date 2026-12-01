import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/image/image_save.dart';
import 'package:kilikili/common/widgets/select_mask.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/services/rust/rust_audio.dart'
    show AudioPlaylistSource;
import 'package:kilikili/models/common/badge_type.dart';
import 'package:kilikili/models/common/stat_type.dart';
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:kilikili/pages/audio/view.dart';
import 'package:kilikili/pages/fav_detail/controller.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/duration_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

// 收藏视频卡片 - 水平布局
class FavVideoCardH extends StatelessWidget {
  final FavMedia item;
  final int? index;
  final BaseFavController? ctr;

  const FavVideoCardH({
    super.key,
    required this.item,
    this.index,
    this.ctr,
  }) : assert(ctr == null || index != null);

  bool get isSort => ctr == null;

  /// 去哪由 Rust 判（`bili_domain::mine::FavMediaOpenKind`，#424）。
  void _onTap() {
    switch (item.openKind) {
      case FavMediaOpenKind.space:
        Get.toNamed('/member?mid=${item.upperMid}');
      case FavMediaOpenKind.audio:
        AudioPage.toAudioPage(
          oid: item.id!,
          itemType: 3,
          from: AudioPlaylistSource.audioCard,
        );
      case FavMediaOpenKind.pgc:
        PageUtils.viewPgc(
          seasonId: item.ogvSeasonId,
          epId: item.id,
        );
      case FavMediaOpenKind.video:
        ctr!.onViewFav(item, index);
    }
  }

  @override
  Widget build(BuildContext context) {
    final isOwner = !isSort && ctr!.isOwner;
    final enableMultiSelect = ctr?.enableMultiSelect.value ?? false;
    final colorScheme = ColorScheme.of(context);
    final onLongPress = isSort || enableMultiSelect
        ? null
        : isOwner
        ? () {
            ctr!
              ..enableMultiSelect.value = true
              ..onSelect(item);
          }
        : () => imageSaveDialog(
            title: item.title,
            cover: item.cover,
            bvid: item.bvid,
          );
    final badge = switch (item.badge) {
      null => null,
      FavMediaBadge(kind: FavMediaBadgeKind.audio) => '音频',
      FavMediaBadge(:final text) => text,
    };
    final date = DateFormatUtils.dateFormat(item.favTime);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      child: CoverScrimCard(
        cover: item.cover,
        title: item.title ?? '',
        upName: item.upperName,
        onTap: isSort
            ? null
            : enableMultiSelect
            ? () => ctr!.onSelect(item)
            : _onTap,
        onLongPress: onLongPress,
        onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
        topStats: item.isOgv
            ? const []
            : [
                (StatType.play, item.playCount),
                (StatType.danmaku, item.danmakuCount),
              ],
        topDuration: item.duration != null && item.duration! > 0
            ? DurationUtils.formatDuration(item.duration)
            : null,
        coverOverlays: [
          if (badge != null && badge.isNotEmpty)
            PBadge(
              text: badge,
              bottom: 6,
              right: 6,
              type: PBadgeType.gray,
            ),
        ],
        foregroundOverlays: [
          if (!isSort)
            Positioned.fill(
              child: selectMask(colorScheme, ctr!.isChecked(item)),
            ),
        ],
        metaBuilder: (context, colors) => [
          if (item.isOgv && item.intro?.isNotEmpty == true)
            Flexible(
              child: Text(
                item.intro!,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(fontSize: 11, color: colors.subtitle),
              ),
            ),
        ],
        date: date,
        trailing: isOwner
            ? SizedBox.square(
                dimension: 29,
                child: IconButton(
                  tooltip: '取消收藏',
                  padding: EdgeInsets.zero,
                  icon: const Icon(Icons.clear, size: 18),
                  onPressed: () => showDialog(
                    context: context,
                    builder: (context) => AlertDialog(
                      title: const Text('提示'),
                      content: const Text('要取消收藏吗?'),
                      actions: [
                        TextButton(
                          onPressed: Get.back,
                          child: Text(
                            '取消',
                            style: TextStyle(color: colorScheme.outline),
                          ),
                        ),
                        TextButton(
                          onPressed: () {
                            Get.back();
                            ctr!.onCancelFav(index!, item.resource);
                          },
                          child: const Text('确定取消'),
                        ),
                      ],
                    ),
                  ),
                ),
              )
            : null,
      ),
    );
  }
}
