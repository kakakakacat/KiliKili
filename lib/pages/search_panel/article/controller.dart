import 'dart:math';

import 'package:kilikili/models/search/result.dart';
import 'package:kilikili/pages/article/view.dart';
import 'package:kilikili/pages/search/widgets/search_text.dart';
import 'package:kilikili/pages/search_panel/controller.dart';
import 'package:kilikili/utils/extension/context_ext.dart';
import 'package:kilikili/services/rust/rust_search.dart';
import 'package:kilikili/services/rust/rust_search_filter.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class SearchArticleController
    extends SearchPanelController<SearchArticleData, SearchArticleItem> {
  SearchArticleController({
    required super.keyword,
    required super.searchType,
    required super.tag,
  });

  @override
  void onInit() {
    super.onInit();
    articleZone = Rxn(RustSearchFilter.tables.articleZones.firstOrNull);
    jump2Article();
  }

  void jump2Article() {
    String? cvid = RegExp(
      r'^cv(id)?(\d+)$',
      caseSensitive: false,
    ).matchAsPrefix(keyword)?.group(2);
    if (cvid != null) {
      WidgetsBinding.instance.addPostFrameCallback(
        (_) => ArticlePage.toArticlePage(id: cvid, type: .read),
      );
    }
  }

  // 初值只是界面上「排序: 综合排序」那行字：`order` 仍从空串起步，与基线
  // 一致（基线也是选过之后才把 `totalrank` 写进 `order`）。
  final articleOrder = Rxn(RustSearchFilter.tables.articleOrders.firstOrNull);

  void onShowFilterDialog(BuildContext context) {
    showModalBottomSheet(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      constraints: BoxConstraints(
        maxWidth: min(640, context.mediaQueryShortestSide),
      ),
      builder: (context) {
        final theme = Theme.of(context);
        return SingleChildScrollView(
          padding: EdgeInsets.only(
            top: 20,
            left: 16,
            right: 16,
            bottom: 100 + MediaQuery.viewPaddingOf(context).bottom,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              const SizedBox(height: 10),
              const Text('排序', style: TextStyle(fontSize: 16)),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: RustSearchFilter.tables.articleOrders.map(
                  (e) {
                    final isCurr = e == articleOrder.value;
                    return SearchText(
                      text: e.label,
                      onTap: (_) {
                        articleOrder.value = e;
                        order = e.order;
                        onSortSearch(label: e.label);
                      },
                      bgColor: isCurr
                          ? theme.colorScheme.secondaryContainer
                          : null,
                      textColor: isCurr
                          ? theme.colorScheme.onSecondaryContainer
                          : null,
                    );
                  },
                ).toList(),
              ),
              const SizedBox(height: 20),
              const Text('分区', style: TextStyle(fontSize: 16)),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: RustSearchFilter.tables.articleZones.map(
                  (e) {
                    final isCurr = e == articleZone!.value;
                    return SearchText(
                      text: e.label,
                      onTap: (_) {
                        articleZone!.value = e;
                        onSortSearch(label: e.label);
                      },
                      bgColor: isCurr
                          ? theme.colorScheme.secondaryContainer
                          : null,
                      textColor: isCurr
                          ? theme.colorScheme.onSecondaryContainer
                          : null,
                    );
                  },
                ).toList(),
              ),
            ],
          ),
        );
      },
    );
  }
}
