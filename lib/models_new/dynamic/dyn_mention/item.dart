import 'package:kilikili/pages/common/multi_select/base.dart';

/// 「@ 谁」的选择结果。
///
/// ## 为什么留在 Dart
///
/// @ 提及搜索的请求与分组解析已随 #488 迁到 Rust（`bili_api::dyn_list`，
/// 结果是 `MentionGroup` / `MentionUser`），`fromJson` 与分组模型一并删了。
/// 留下的这个类不是协议模型，而是**宿主的选择态**：它带着多选 mixin 的
/// 可变 `checked`，按 `uid` 判等以便放进 `Set`，并且另有评论、转发、
/// 专栏、动态详情等七八处从作者信息现造一个塞进发布页的输入框。换成 FRB
/// 的不可变结构等于把这些调用点连同多选组件一起改掉。随发布页（富文本
/// 输入，`createDynamic` 那一单，#150）迁走时删。
class MentionItem with MultiSelectData {
  final String? face;
  final int? fans;
  final String? name;
  final String? uid;

  MentionItem({
    required this.face,
    this.fans,
    required this.name,
    required this.uid,
  });

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) {
      return true;
    }
    if (other is MentionItem) {
      return uid == other.uid;
    }
    return false;
  }

  @override
  int get hashCode => uid.hashCode;
}
