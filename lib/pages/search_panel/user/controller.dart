import 'dart:math';

import 'package:kilikili/models/search/result.dart';
import 'package:kilikili/pages/search/widgets/search_text.dart';
import 'package:kilikili/pages/search_panel/controller.dart';
import 'package:kilikili/utils/extension/context_ext.dart';
import 'package:kilikili/services/rust/rust_search.dart';
import 'package:kilikili/services/rust/rust_search_filter.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class SearchUserController
    extends SearchPanelController<SearchUserData, SearchUserItem> {
  SearchUserController({
    required super.keyword,
    required super.searchType,
    required super.tag,
  });

  @override
  void onInit() {
    super.onInit();
    userType = Rxn(RustSearchFilter.tables.userTypes.firstOrNull);
    userOrder = Rxn(RustSearchFilter.tables.userOrders.firstOrNull);
  }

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
              const Text('用户粉丝数及等级排序顺序', style: TextStyle(fontSize: 16)),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: RustSearchFilter.tables.userOrders.map(
                  (e) {
                    final isCurr = e == userOrder!.value;
                    return SearchText(
                      text: e.label,
                      onTap: (_) {
                        userOrder!.value = e;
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
              const Text('用户分类', style: TextStyle(fontSize: 16)),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: RustSearchFilter.tables.userTypes.map(
                  (e) {
                    final isCurr = e == userType!.value;
                    return SearchText(
                      text: e.label,
                      onTap: (_) {
                        userType!.value = e;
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
