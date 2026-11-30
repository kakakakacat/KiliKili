import 'package:kilikili/models/common/sponsor_block/segment_type.dart';
import 'package:kilikili/models/common/sponsor_block/skip_type.dart';
import 'package:kilikili/rust/api/sponsor_block.dart' show PlannedSkipSegment;

/// 一条生效片段的展示模型：Rust 判定结果（[PlannedSkipSegment]）换成界面要的
/// 枚举。
///
/// 跳过方式怎么定、跳没跳过都不在这里——判定在
/// `bili_domain::sponsor_block::skip`（#387），跟踪状态由 `BlockMixin` 存着
/// 跨 FFI 传。这里只剩查表，留着它是因为 `listData` 靠对象身份去重。
class SegmentModel {
  SegmentModel.fromPlanned(PlannedSkipSegment planned)
    : uuid = planned.uuid,
      // Rust 只放行启用表里的分类，启用表又是从 `SegmentType` 生成的，
      // 所以这里查得到。
      segmentType = SegmentType.values.byName(planned.category),
      segment = (planned.startMs, planned.endMs),
      skipType = SkipType.values[planned.mode];

  final String uuid;
  final SegmentType segmentType;
  final (int, int) segment;
  final SkipType skipType;
}
