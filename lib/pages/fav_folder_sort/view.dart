import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/common/widgets/reorder_mixin.dart';
import 'package:kilikili/common/widgets/scaffold/simple_scaffold.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:kilikili/pages/fav/video/controller.dart';
import 'package:kilikili/pages/fav/video/widgets/item.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class FavFolderSortPage extends StatefulWidget {
  const FavFolderSortPage({super.key, required this.favController});

  final FavController favController;

  @override
  State<FavFolderSortPage> createState() => _FavFolderSortPageState();
}

class _FavFolderSortPageState extends State<FavFolderSortPage>
    with ReorderMixin {
  FavController get _favController => widget.favController;

  late List<FavFolder> sortList = List<FavFolder>.from(
    _favController.loadingState.value.data!,
  );

  @override
  Widget build(BuildContext context) {
    return SimpleScaffold(
      appBar: AppBar(
        title: const Text('收藏夹排序'),
        actions: [
          TextButton(
            onPressed: () async {
              final res = await RustFav.sortFavFolder(
                sort: RustFav.folderSortPayload([for (final item in sortList) item.id]),
              );
              if (res.isSuccess) {
                SmartDialog.showToast('排序完成');
                _favController.loadingState.value = Success(sortList);
                if (mounted) {
                  Get.back();
                }
              } else {
                res.toast();
              }
            },
            child: const Text('完成'),
          ),
          const SizedBox(width: 16),
        ],
      ),
      body: _buildBody,
    );
  }

  void onReorderItem(int oldIndex, int newIndex) {
    if (!RustFav.folderReorderAllowed(oldIndex, newIndex)) {
      SmartDialog.showToast('默认收藏夹不支持排序');
      return;
    }

    sortList.insert(newIndex, sortList.removeAt(oldIndex));

    setState(() {});
  }

  Widget get _buildBody {
    return ReorderableListView.builder(
      onReorderItem: onReorderItem,
      proxyDecorator: proxyDecorator,
      physics: const AlwaysScrollableScrollPhysics(),
      itemCount: sortList.length,
      padding:
          MediaQuery.viewPaddingOf(context).copyWith(top: 0) +
          const EdgeInsets.only(bottom: 100),
      itemBuilder: (context, index) {
        final item = sortList[index];
        final key = item.id.toString();
        return SizedBox(
          key: Key(key),
          // 封面原来的高度 + 封面下方标题区（#295）。
          height: 110 + CoverScrimCard.textExtent(),
          child: FavVideoItem(
            heroTag: key,
            item: item,
            onLongPress: index == 0
                ? () => SmartDialog.showToast('默认收藏夹不支持排序')
                : null,
          ),
        );
      },
    );
  }
}
