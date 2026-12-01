import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models_new/dynamic/dyn_mention/item.dart';
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/rust/api/dyn_list.dart' show MentionGroup;
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

/// 一组可 @ 的人。条目转成宿主的选择态 [MentionItem]（带多选的 `checked`，
/// 见它的类注释），每页只转一次，勾选状态才留得住。
typedef MentionGroupEntry = ({String name, List<MentionItem> items});

class DynMentionController
    extends CommonListController<List<MentionGroup>, MentionGroupEntry> {
  final focusNode = FocusNode();
  final controller = TextEditingController();

  final RxBool enableClear = false.obs;

  final RxBool showBtn = false.obs;
  Set<MentionItem>? mentionList;

  void updateBtn() {
    showBtn.value = mentionList?.isNotEmpty == true;
  }

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  Future<void> onRefresh() {
    mentionList?.clear();
    showBtn.value = false;
    return super.onRefresh();
  }

  @override
  List<MentionGroupEntry>? getDataList(List<MentionGroup> response) => [
    for (final g in response)
      (
        name: g.name,
        items: [
          for (final u in g.users)
            MentionItem(
              face: u.face,
              fans: u.fans?.toInt(),
              name: u.name,
              uid: u.uid,
            ),
        ],
      ),
  ];

  @override
  Future<LoadingState<List<MentionGroup>>> customGetData() =>
      RustDynamic.mentionSearch(keyword: controller.text);

  @override
  void onClose() {
    focusNode.dispose();
    controller.dispose();
    mentionList?.clear();
    mentionList = null;
    super.onClose();
  }

  void onCheck(bool? value, MentionItem item) {
    if (value == true) {
      (mentionList ??= <MentionItem>{}).add(item);
    } else {
      mentionList!.remove(item);
    }
    updateBtn();
  }
}
