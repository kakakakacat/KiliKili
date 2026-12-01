import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/image/image_save.dart';
import 'package:kilikili/common/widgets/progress_bar/video_progress_indicator.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/common/widgets/video_popup_menu.dart';
import 'package:kilikili/models/common/badge_type.dart';
import 'package:kilikili/models/common/stat_type.dart';
import 'package:kilikili/models_new/space/space_archive/item.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/duration_utils.dart';
import 'package:kilikili/utils/extension/dimension_ext.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:material_ui/material_ui.dart';

class VideoCardHMemberVideo extends StatelessWidget {
  const VideoCardHMemberVideo({
    super.key,
    required this.videoItem,
    this.onTap,
    this.bvid,
    this.fromViewAid,
  });

  final SpaceArchiveItem videoItem;
  final VoidCallback? onTap;
  final dynamic bvid;
  final String? fromViewAid;

  void _open() {
    if (onTap case final tap?) {
      tap();
      return;
    }
    final isPgc = videoItem.isPgc;
    final isPugv = videoItem.isPugv;
    if ((isPgc || isPugv) && videoItem.uri?.isNotEmpty == true) {
      if (PageUtils.viewPgcFromUri(videoItem.uri!, isPgc: isPgc)) return;
    }
    if (videoItem.bvid == null || videoItem.cid == null) return;
    bool isVertical = false;
    if (videoItem.uri case final uri?) isVertical = uri.isVerticalFromUri;
    PageUtils.toVideoPage(
      bvid: videoItem.bvid,
      cid: videoItem.cid!,
      cover: videoItem.cover,
      title: videoItem.title,
      isVertical: isVertical,
    );
  }

  @override
  Widget build(BuildContext context) {
    final colorScheme = ColorScheme.of(context);
    final isCurr =
        fromViewAid == videoItem.param ||
        (videoItem.bvid != null && videoItem.bvid == bvid);
    // 进度与角标怎么判在 `bili_domain::space_rules`（#462）。
    final progress = videoItem.raw.progressView;
    final badge = videoItem.raw.badgeView;
    final date = videoItem.seasonMtime != null
        ? DateFormatUtils.dateFormat(videoItem.seasonMtime)
        : videoItem.publishTimeText ?? '';
    void onLongPress() => imageSaveDialog(
      title: videoItem.title,
      cover: videoItem.cover,
      bvid: videoItem.bvid,
    );
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      child: CoverScrimCard(
        cover: videoItem.cover,
        title: videoItem.title,
        titleStyle: isCurr
            ? const TextStyle(fontWeight: FontWeight.bold)
            : null,
        onTap: _open,
        onLongPress: onLongPress,
        onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
        topStats: [
          (StatType.play, videoItem.stat.view),
          (StatType.danmaku, videoItem.stat.danmu),
        ],
        topDuration: progress != null
            ? progress.finished
                  ? '已看完'
                  : '${DurationUtils.formatDuration(progress.progress.toInt())}/${DurationUtils.formatDuration(progress.duration.toInt())}'
            : videoItem.duration > 0
            ? DurationUtils.formatDuration(videoItem.duration)
            : null,
        coverOverlays: [
          if (badge != null)
            PBadge(
              text: badge.text,
              bottom: 6,
              right: 6,
              type: badge.charging ? PBadgeType.error : PBadgeType.primary,
            ),
          if (isCurr)
            const PBadge(text: '上次观看', top: 82, left: 6, type: PBadgeType.gray),
        ],
        foregroundOverlays: [
          if (progress != null)
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: VideoProgressIndicator(
                color: colorScheme.primary,
                backgroundColor: colorScheme.secondaryContainer,
                progress: progress.progress.toInt() / progress.duration.toInt(),
              ),
            ),
        ],
        date: date,
        trailing: VideoPopupMenu(iconSize: 17, videoItem: videoItem),
      ),
    );
  }
}
