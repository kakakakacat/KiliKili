import 'package:kilikili/models_new/sponsor_block/segment_item.dart';
import 'package:kilikili/services/rust/rust_sponsor_block.dart'
    show SkipSegment;

/// typed 直连的过渡适配：Rust 的 [SkipSegment] → 基线的 `SegmentItemModel`。
///
/// ## 为什么还需要它
///
/// `SegmentItemModel` 不只被网络路径使用，还有尚未迁移的生产者：
/// PGC 的 `clip_info_list`（`PlayUrlModel.clipInfoList`）、下载条目的本地
/// 缓存（`BiliDownloadEntryInfo.segments`）。只要它们还在产出这个类型，它就
/// 删不掉。（SponsorBlock 的写接口原本也是一个，#388 迁到 Rust 后提交片段
/// 直接回传 [SkipSegment]。）
///
/// 所以本次迁移的边界是**网络边界**：跨 FFI 的形状不再是 JSON 字符串、
/// 不再有 normalize/denormalize 双写；而运行时共享模型要等它的其余生产者
/// 一起迁移；它们都迁走时本文件应当整体删除。
///
/// 这条经验对其他切片同样适用：**先看共享运行时模型还有几个生产者**，
/// 只迁其中一个的话，模型删不掉是正常的，不要为此把别的切片拖进来。
extension RustSkipSegmentCompat on SkipSegment {
  SegmentItemModel toItemModel() => SegmentItemModel(
    cid: cid,
    category: category,
    actionType: actionType,
    segment: [startMs, endMs],
    uuid: uuid,
    videoDuration: videoDurationMs,
    votes: votes,
  );
}

/// 反方向：下载条目缓存里的片段（`BiliDownloadEntryInfo.segments`）→ Rust 的
/// [SkipSegment]，喂给跳过判定（#387，判定已在 Rust）。随下载缓存迁移删除。
extension SegmentItemModelToRust on SegmentItemModel {
  SkipSegment toSkipSegment() => SkipSegment(
    uuid: uuid,
    category: category,
    actionType: actionType,
    startMs: segment[0],
    endMs: segment[1],
    videoDurationMs: videoDuration?.toDouble(),
    votes: votes,
    cid: cid,
  );
}
