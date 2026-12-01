import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/common/widgets/image/image_save.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/common/widgets/video_card/video_card_v.dart';
import 'package:kilikili/http/search.dart';
import 'package:kilikili/models/common/stat_type.dart';
import 'package:kilikili/services/rust/rust_space.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/duration_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:material_ui/material_ui.dart';

class MemberCoinLikeItem extends StatelessWidget {
  final CoinLikeArcItem item;

  const MemberCoinLikeItem({
    super.key,
    required this.item,
  });

  /// 去哪由 Rust 判（`space_rules::space_coin_like_open`）。
  Future<void> _onTap() async {
    switch (item.openKind) {
      case SpaceItemOpen.pgcUri:
        PageUtils.viewPgcFromUri(item.uri!);
      case SpaceItemOpen.video:
        final res = await SearchHttp.ab2cWithDimension(aid: item.param);
        final cid = res?.cid;
        if (cid != null) {
          PageUtils.toVideoPage(
            aid: int.parse(item.param!),
            cid: cid,
            cover: item.cover,
            title: item.title,
            dimension: res!.dimension,
          );
        }
      case SpaceItemOpen.pgcEp || SpaceItemOpen.uri || SpaceItemOpen.none:
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    void onLongPress() => imageSaveDialog(
      title: item.title,
      cover: item.cover,
      aid: item.param,
    );
    return CoverScrimCard(
      cover: item.cover,
      title: '${item.title}',
      onTap: _onTap,
      onLongPress: onLongPress,
      onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
      coverOverlays: [
        if (item.isCooperation == true)
          const PBadge(text: '合作', bottom: 6, right: 6)
        else if (item.isSteins == true)
          const PBadge(text: '互动', bottom: 6, right: 6),
      ],
      topStats: [
        (StatType.play, item.play),
        (StatType.danmaku, item.danmaku),
      ],
      topDuration: item.duration != null && item.duration! > 0
          ? DurationUtils.formatDuration(item.duration)
          : null,
      date: DateFormatUtils.dateFormat(
        item.ctime,
        short: VideoCardV.shortFormat,
        long: VideoCardV.longFormat,
      ),
    );
  }
}
