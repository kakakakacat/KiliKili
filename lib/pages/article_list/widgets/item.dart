import 'package:kilikili/common/style.dart';
import 'package:kilikili/common/widgets/image/network_img_layer.dart';
import 'package:kilikili/common/widgets/stat/stat.dart';
import 'package:kilikili/models/common/stat_type.dart';
import 'package:kilikili/rust/api/article.dart'
    show ArticleKind, articleListItemTarget;
import 'package:kilikili/rust/api/dynamic.dart' as rust;
import 'package:kilikili/pages/article/view.dart';
import 'package:material_ui/material_ui.dart';

class ArticleListItem extends StatelessWidget {
  const ArticleListItem({
    super.key,
    required this.item,
  });

  final rust.ArticleListItemData item;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Material(
      type: MaterialType.transparency,
      child: InkWell(
        onTap: () {
          // 有动态 id 按图文、否则按 cv 号（Rust `list_item_target`，#495）。
          final target = articleListItemTarget(
            dynIdStr: item.dynIdStr,
            id: item.id,
          );
          if (target == null) return;
          ArticlePage.toArticlePage(
            id: target.id,
            type: target.kind == ArticleKind.opus ? .opus : .read,
          );
        },
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: Style.safeSpace,
            vertical: 5,
          ),
          child: Row(
            spacing: 10,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (item.imageUrls.isNotEmpty)
                AspectRatio(
                  aspectRatio: Style.aspectRatio,
                  child: LayoutBuilder(
                    builder: (context, boxConstraints) {
                      return NetworkImgLayer(
                        src: item.imageUrls.first,
                        width: boxConstraints.maxWidth,
                        height: boxConstraints.maxHeight,
                      );
                    },
                  ),
                ),
              Expanded(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      item.title!,
                      style: const TextStyle(
                        fontSize: 14,
                        height: 1.42,
                        letterSpacing: 0.3,
                      ),
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                    ),
                    const SizedBox(height: 3),
                    if (item.summary != null)
                      Text(
                        item.summary!,
                        style: TextStyle(
                          fontSize: 12,
                          color: theme.colorScheme.outline,
                        ),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                      ),
                    const Spacer(),
                    Row(
                      spacing: 16,
                      children: [
                        StatWidget(
                          value: item.stats?.view?.toInt(),
                          color: theme.colorScheme.outline,
                          type: StatType.view,
                        ),
                        StatWidget(
                          type: StatType.like,
                          value: item.stats?.like?.toInt(),
                          color: theme.colorScheme.outline,
                        ),
                        StatWidget(
                          type: StatType.reply,
                          value: item.stats?.reply?.toInt(),
                          color: theme.colorScheme.outline,
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
