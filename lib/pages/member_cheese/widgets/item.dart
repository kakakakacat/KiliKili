import 'package:kilikili/common/widgets/badge.dart';
import 'package:kilikili/services/rust/rust_space.dart' show spaceCheeseMarks;
import 'package:kilikili/common/widgets/image/image_save.dart';
import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:material_ui/material_ui.dart';

class MemberCheeseItem extends StatelessWidget {
  const MemberCheeseItem({
    super.key,
    this.cover,
    this.title,
    this.marks,
    this.seasonId,
    this.status,
    this.ctime,
    this.onRemove,
  });

  final String? cover, title, status;
  final List<String>? marks;
  final int? seasonId, ctime;
  final VoidCallback? onRemove;

  @override
  Widget build(BuildContext context) {
    void onLongPress() => imageSaveDialog(title: title, cover: cover);
    // 连接符在 Rust（`space_rules::space_cheese_marks`，#465）。
    final badge = marks == null ? '' : spaceCheeseMarks(marks: marks!);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
      child: CoverScrimCard(
        cover: cover,
        title: title ?? '',
        onTap: () => PageUtils.viewPugv(seasonId: seasonId),
        onLongPress: onLongPress,
        onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
        coverOverlays: [
          if (badge.isNotEmpty) PBadge(text: badge, top: 6, right: 6),
        ],
        metaBuilder: status?.isNotEmpty == true
            ? (context, colors) => [
                Flexible(
                  child: Text(
                    status!,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(fontSize: 11, color: colors.subtitle),
                  ),
                ),
              ]
            : null,
        date: ctime == null ? null : '收藏于${DateFormatUtils.dateFormat(ctime)}',
        trailing: onRemove == null
            ? null
            : IconButton(
                tooltip: '移除',
                padding: EdgeInsets.zero,
                onPressed: onRemove,
                icon: const Icon(Icons.clear, size: 18),
              ),
      ),
    );
  }
}
