import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/progress_bar/video_progress_indicator.dart';
import 'package:kilikili/common/widgets/select_mask.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/http/search.dart';
import 'package:kilikili/models/common/stat_type.dart';
import 'package:kilikili/models_new/video/video_detail/dimension.dart';
import 'package:kilikili/services/rust/rust_history.dart';
import 'package:kilikili/pages/later/controller.dart';
import 'package:kilikili/utils/duration_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:material_ui/material_ui.dart';

/// 角标。判定（优先级、要不要让到顶部信息行下面）在 Rust
/// （[LaterItem.badgeView]，#421），这里只管文案、颜色与位置。
Widget? laterLabel(LaterItem item) {
  final badge = item.badgeView;
  if (badge == null) return null;
  // #124 的顶部信息行不存在时，保留角标原来的贴顶位置。
  final top = badge.belowTopRow ? 54.0 : 6.0;
  return switch (badge.kind) {
    LaterBadgeKind.charging => PBadge(
      text: '充电专属',
      top: top,
      right: 6.0,
      type: .error,
    ),
    LaterBadgeKind.cooperation => PBadge(text: '合作', top: top, right: 6.0),
    LaterBadgeKind.pgc => PBadge(text: badge.text, top: top, right: 6.0),
    LaterBadgeKind.pugv => PBadge(text: '课堂', top: top, right: 6.0),
  };
}

/// 「看到哪」或时长的文案。判定在 Rust（[LaterItem.progressView]），
/// 时长的格式化是宿主的。没有进度也没有时长时为 `null`。
String? laterProgressText(LaterItem item) {
  final view = item.progressView;
  if (view.hasProgress) {
    return view.finished
        ? '已看完'
        : '${DurationUtils.formatDuration(item.progress)}/${DurationUtils.formatDuration(item.duration)}';
  }
  return view.showDuration ? DurationUtils.formatDuration(item.duration) : null;
}

/// 封面上的进度条与时长角标。
///
/// 与 [laterLabel] 同理：基线把它做成 `LaterItemModel.progressIndicator`，
/// 是渲染，随 S7 #57 搬到这里。列表卡片自己内联画了一份（它把时长放在
/// `topDuration`），这个版本给「我的」页那种叠在封面上的小卡片用。
Iterable<Widget> laterProgressIndicator(
  LaterItem item,
  ColorScheme colorScheme,
) sync* {
  final view = item.progressView;
  final text = laterProgressText(item);
  if (text == null) return;
  yield PBadge(
    text: text,
    right: 6,
    bottom: view.hasProgress ? 8 : 6.0,
    type: .gray,
  );
  if (view.hasProgress) {
    yield Positioned(
      left: 0,
      bottom: 0,
      right: 0,
      child: VideoProgressIndicator(
        color: colorScheme.primary,
        backgroundColor: colorScheme.secondaryContainer,
        progress: view.ratio,
      ),
    );
  }
}

class VideoCardHLater extends StatelessWidget {
  const VideoCardHLater({
    super.key,
    required this.ctr,
    required this.index,
    required this.videoItem,
    required this.onViewLater,
  });

  final int index;
  final BaseLaterController ctr;
  final LaterItem videoItem;
  final ValueChanged<int> onViewLater;

  @override
  Widget build(BuildContext context) {
    final colorScheme = ColorScheme.of(context);
    final enableMultiSelect = ctr.enableMultiSelect.value;
    final progressView = videoItem.progressView;
    final hasProgress = progressView.hasProgress;
    final isPgc = videoItem.pgcCard;
    final label = laterLabel(videoItem);
    final onLongPress = enableMultiSelect
        ? null
        : () => ctr
            ..enableMultiSelect.value = true
            ..onSelect(videoItem);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      child: CoverScrimCard(
        cover: videoItem.pic,
        title: isPgc
            ? videoItem.seasonTitle ?? videoItem.title ?? ''
            : videoItem.title ?? '',
        upName: isPgc ? null : videoItem.ownerName,
        onTap: enableMultiSelect
            ? () => ctr.onSelect(videoItem)
            : () => onPushLater(videoItem, onViewLater: onViewLater),
        onLongPress: onLongPress,
        onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
        topStats: isPgc
            ? const []
            : [
                (StatType.play, videoItem.view),
                (StatType.danmaku, videoItem.danmaku),
              ],
        topDuration: laterProgressText(videoItem),
        coverOverlays: [
          ?label,
        ],
        foregroundOverlays: [
          if (hasProgress)
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: VideoProgressIndicator(
                color: colorScheme.primary,
                backgroundColor: colorScheme.secondaryContainer,
                progress: progressView.ratio,
              ),
            ),
          Positioned.fill(
            child: selectMask(colorScheme, ctr.isChecked(videoItem)),
          ),
        ],
        metaBuilder: isPgc && videoItem.subtitle?.isNotEmpty == true
            ? (context, colors) => [
                Flexible(
                  child: Text(
                    videoItem.subtitle!,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(fontSize: 11, color: colors.subtitle),
                  ),
                ),
              ]
            : null,
        trailing: IconButton(
          tooltip: '移除',
          padding: EdgeInsets.zero,
          onPressed: () => ctr.toViewDel(context, index, videoItem.aid!),
          icon: const Icon(Icons.clear, size: 18),
        ),
      ),
    );
  }
}

Future<void> onPushLater(
  LaterItem item, {
  ValueChanged<int>? onViewLater,
}) async {
  // 去哪由 Rust 判（[LaterItem.openKind]，#423）。
  switch (item.openKind) {
    case LaterOpenKind.pugv:
      PageUtils.viewPugv(seasonId: item.aid);
      return;
    case LaterOpenKind.pgcEpisode:
      PageUtils.viewPgc(epId: item.epId, viewLater: true);
      return;
    case LaterOpenKind.pgcRedirect:
      PageUtils.viewPgcFromUri(item.redirectUrl!, viewLater: true);
      return;
    case LaterOpenKind.pgcUnavailable:
      return;
    case LaterOpenKind.video:
      break;
  }
  try {
    final cid =
        item.cid ??
        await SearchHttp.ab2c(
          aid: item.aid,
          bvid: item.bvid,
        );
    if (cid != null) {
      if (onViewLater != null) {
        onViewLater(cid);
      } else {
        await PageUtils.toVideoPage(
          bvid: item.bvid,
          cid: cid,
          cover: item.pic,
          title: item.title,
          // Rust 给的宽高已按 rotate 摆正，这里只是装进宿主的容器。
          dimension: item.width == null || item.height == null
              ? null
              : Dimension(width: item.width, height: item.height),
          extraArguments: const {'viewLater': true},
        );
      }
    }
  } catch (err) {
    SmartDialog.showToast(err.toString());
  }
}
