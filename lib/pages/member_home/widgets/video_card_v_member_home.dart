import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/image/image_save.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/http/search.dart';
import 'package:kilikili/models/common/badge_type.dart';
import 'package:kilikili/models_new/space/space_archive/item.dart';
import 'package:kilikili/models_new/video/video_detail/dimension.dart';
import 'package:kilikili/services/rust/rust_space.dart' show SpaceItemOpen;
import 'package:kilikili/utils/app_scheme.dart';
import 'package:kilikili/utils/duration_utils.dart';
import 'package:kilikili/utils/id_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:material_ui/material_ui.dart';

// 视频卡片 - 垂直布局
class VideoCardVMemberHome extends StatelessWidget {
  final SpaceArchiveItem videoItem;

  const VideoCardVMemberHome(this.videoItem, {super.key});

  /// 去哪由 Rust 判（`space_rules::space_archive_open`），这里只按种类跳。
  Future<void> onPushDetail() async {
    switch (videoItem.raw.openKind) {
      case SpaceItemOpen.pgcEp:
        PageUtils.viewPgc(epId: .parse(videoItem.param!));
      case SpaceItemOpen.pgcUri:
        PageUtils.viewPgcFromUri(videoItem.uri!);
      case SpaceItemOpen.video:
        final aid = videoItem.param;
        final bvid = videoItem.bvid ?? IdUtils.av2bv(int.parse(aid!));
        int? cid = videoItem.cid;
        Dimension? dimension;
        if (cid == null) {
          if (await SearchHttp.ab2cWithDimension(aid: aid, bvid: bvid)
              case final res?) {
            cid = res.cid;
            dimension = res.dimension;
          }
        }
        if (cid != null) {
          PageUtils.toVideoPage(
            bvid: bvid,
            cid: cid,
            cover: videoItem.cover,
            title: videoItem.title,
            dimension: dimension,
          );
        }
      case SpaceItemOpen.uri:
        PiliScheme.routePushFromUrl(videoItem.uri!);
      case SpaceItemOpen.none:
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    void onLongPress() => imageSaveDialog(
      title: videoItem.title,
      cover: videoItem.cover,
      aid: videoItem.param,
      bvid: videoItem.bvid,
    );
    return CoverScrimCard(
      cover: videoItem.cover,
      title: videoItem.title,
      onTap: onPushDetail,
      onLongPress: onLongPress,
      onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
      coverOverlays: [
        if (videoItem.duration > 0)
          PBadge(
            // 时长原本在右下角，那里现在是文案遮罩（issue #108）。
            top: 6,
            right: 6,
            size: PBadgeSize.small,
            type: PBadgeType.gray,
            text: DurationUtils.formatDuration(videoItem.duration),
          ),
        if (videoItem.badges.isNotEmpty)
          PBadge(
            text: videoItem.badges.join('|'),
            top: 6,
            left: 6,
            type: videoItem.badges.first == '充电专属'
                ? PBadgeType.error
                : PBadgeType.primary,
          )
        else if (videoItem.isCooperation)
          const PBadge(text: '合作', top: 6, left: 6)
        else if (videoItem.isSteins)
          const PBadge(text: '互动', top: 6, left: 6),
      ],
    );
  }
}
