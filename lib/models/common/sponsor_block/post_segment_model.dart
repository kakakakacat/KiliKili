import 'package:kilikili/common/widgets/pair.dart';
import 'package:kilikili/models/common/sponsor_block/action_type.dart';
import 'package:kilikili/models/common/sponsor_block/segment_type.dart';
import 'package:kilikili/rust/api/sponsor_block.dart' show SponsorNewSegment;

/// 提交面板与「动态截图」对话框里**可编辑的表单状态**。
///
/// 为什么留在 Dart（#388）：它是界面上原地改写的可变状态，动态截图那边也拿它
/// 当时间段选择器用（`lib/plugin/pl_player/view/view.dart`），不只为提交接口
/// 存在。编辑规则（分类 × 动作 × 起止的约束）已在 Rust
/// （`bili_domain::sponsor_block::submit`），这里只做形状转换：每次编辑都
/// [toRust] → 调 Rust → [assign] 写回。随 Flutter 宿主整体退场删除。
class PostSegmentModel {
  PostSegmentModel({
    required this.segment,
    required this.category,
    required this.actionType,
  });
  Pair<double, double> segment;
  SegmentType category;
  ActionType actionType;

  SponsorNewSegment toRust() => SponsorNewSegment(
    startSec: segment.first,
    endSec: segment.second,
    category: category.name,
    actionType: actionType.name,
  );

  void assign(SponsorNewSegment s) {
    segment.first = s.startSec;
    segment.second = s.endSec;
    category = SegmentType.values.byName(s.category);
    actionType = ActionType.values.byName(s.actionType);
  }
}
