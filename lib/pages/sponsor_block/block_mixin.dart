import 'dart:async' show StreamSubscription, Timer;

import 'package:kilikili/common/widgets/dialog/simple_dialog_option.dart';
import 'package:kilikili/common/widgets/progress_bar/segment_progress_bar.dart';
import 'package:kilikili/http/sponsor_block.dart';
import 'package:kilikili/models/common/sponsor_block/segment_model.dart';
import 'package:kilikili/models/common/sponsor_block/segment_type.dart';
import 'package:kilikili/models/common/sponsor_block/skip_type.dart';
import 'package:kilikili/rust/api/sponsor_block.dart' as rust_sb;
import 'package:kilikili/services/rust/rust_sponsor_block.dart';
import 'package:kilikili/utils/duration_utils.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:easy_debounce/easy_throttle.dart';
import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_design_icons_flutter/material_design_icons_flutter.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';

mixin BlockConfigMixin {
  late final pgcSkipType = Pref.pgcSkipType;
  late final enablePgcSkip = pgcSkipType != SkipType.disable;
  late final enableSponsorBlock = Pref.enableSponsorBlock;
  late final enableBlock = enableSponsorBlock || enablePgcSkip;
  late final blockColor = Pref.blockColor;
  late final blockLimit = Pref.blockLimit * 1000;
  late final blockSettings = Pref.blockSettings;
  late final enableList = blockSettings
      .where((item) => item.second != SkipType.disable)
      .map((item) => item.first.name)
      .toSet();

  Color _getColor(SegmentType segment) => blockColor[segment.index];
}

mixin BlockMixin on GetxController {
  // 跳过判定在 Rust（`bili_domain::sponsor_block::skip`，#387），这里只存
  // 它的输入与跟踪状态，每次原样传过去、拿回来。三张表下标一一对应。
  List<rust_sb.PlannedSkipSegment> _planned = const [];
  List<bool> _handled = const [];
  int _lastSec = -1;
  BlockConfigMixin get blockConfig;
  StreamSubscription<Duration>? _blockListener;
  StreamSubscription<Duration>? get blockListener => _blockListener;
  late final List<SegmentModel> _segmentList = <SegmentModel>[];
  late final RxList<Segment> segmentProgressList = <Segment>[].obs;

  Timer? _skipTimer;
  late final listKey = GlobalKey<AnimatedListState>();
  late final List<Object> listData = [];

  RxString? get videoLabel => null;
  Player? get player;
  Stream<Duration>? get blockPositionStream => player?.stream.position;
  Stream<Duration>? get blockBufferStream => player?.stream.buffer;
  bool get autoPlay;
  int? get timeLength;
  bool get preInitPlayer;
  int get currPosInMilliseconds;
  bool get isFullScreen => false;

  bool get isUgc;
  bool get isFileSource => false;
  late final isBlock = isUgc || !blockConfig.enablePgcSkip;

  Future<void> querySponsorBlock({
    required String bvid,
    required int cid,
  }) async {
    resetBlock();

    // 取片段走 Rust（typed 直连，见 RustSponsorBlock）。
    final result = await RustSponsorBlock.getSkipSegments(bvid: bvid, cid: cid);
    final segments = result.data;
    if (segments != null) {
      handleSBData(segments);
    } else if (result.errorCode != 404) {
      // 404 是「这个视频没有片段」，不是故障，静默处理。
      if (kDebugMode) {
        SmartDialog.showToast(result.errorDetail ?? '获取跳过片段失败');
      }
    }
  }

  Future<void> initSkip() async {
    if (isClosed) return;
    if (_segmentList.isNotEmpty) {
      _blockListener?.cancel();
      await blockBufferStream?.first;
      if (isClosed) return;
      _blockListener = blockPositionStream?.listen(_onPosChanged);
    }
  }

  void _onPosChanged(Duration position) {
    // 同一秒内不过 FFI。Rust 那边也按整秒判（权威在那边），这里只是省掉
    // 每次位置回调都把片段表序列化一遍。
    if (position.inSeconds == _lastSec) return;
    final step = rust_sb.sponsorSkipOnPosition(
      segments: _planned,
      handled: _handled,
      lastSec: _lastSec,
      positionMs: position.inMilliseconds,
    );
    _handled = step.handled;
    _lastSec = step.lastSec;
    switch (step.action) {
      case 1:
        onSkip(_segmentList[step.index]);
      case 2:
        onAddItem(_segmentList[step.index]);
    }
  }

  /// 设置 → Rust 的跳过规则。
  rust_sb.SponsorSkipRules _skipRules() => rust_sb.SponsorSkipRules(
    categories: [
      for (final item in blockConfig.blockSettings)
        if (item.second != SkipType.disable)
          (item.first.name, item.second.index),
    ],
    // blockLimit 是毫秒但可能带小数；整数时长 `< x` 与 `< ceil(x)` 等价。
    minLengthMs: blockConfig.blockLimit.ceil(),
    // 番剧影视不走分类设置，统一用片头片尾的跳过方式（基线 `isBlock`）。
    uniformMode: isBlock ? null : blockConfig.pgcSkipType.index,
  );

  /// 把一批片段**并入**当前列表（基线如此：提交片段后，服务端回传的片段
  /// 追加在已有片段之后；换视频时调用方先 [resetBlock]）。
  void handleSBData(List<rust_sb.SkipSegment> list) {
    if (isClosed || list.isEmpty) return;

    final plan = rust_sb.sponsorSkipPlan(
      segments: list,
      rules: _skipRules(),
      fallbackDurationMs: timeLength,
    );
    final added = plan.segments.map(SegmentModel.fromPlanned).toList();
    _planned = [..._planned, ...plan.segments];
    _handled = [..._handled, ...List.filled(plan.segments.length, false)];
    _segmentList.addAll(added);

    for (final item in added) {
      if (item.segment.$1 == item.segment.$2) {
        videoLabel?.value +=
            '${videoLabel!.value.isNotEmpty ? '/' : ''}${item.segmentType.title}';
      }
    }

    segmentProgressList.addAll([
      for (final (i, mark) in plan.marks.indexed)
        Segment(
          start: mark.start,
          end: mark.end,
          color: blockConfig._getColor(added[i].segmentType),
        ),
    ]);

    if (_blockListener == null && (autoPlay || preInitPlayer)) {
      initSkip();
    }
  }

  void onAddItem(Object item) {
    if (listData.contains(item)) return;
    listData.insert(0, item);
    listKey.currentState?.insertItem(0);
    _skipTimer ??= Timer.periodic(const Duration(seconds: 4), (_) {
      if (listData.isNotEmpty) {
        onRemoveItem(listData.length - 1, listData.last);
      }
    });
  }

  void onRemoveItem(int index, Object item) {
    EasyThrottle.throttle(
      'onRemoveItem',
      const Duration(milliseconds: 500),
      () {
        try {
          listData.removeAt(index);
          if (listData.isEmpty) {
            _stopSkipTimer();
          }
          listKey.currentState?.removeItem(
            index,
            (context, animation) => buildItem(item, animation),
          );
        } catch (_) {}
      },
    );
  }

  Widget buildItem(Object item, Animation<double> animation) =>
      throw UnimplementedError();

  void _stopSkipTimer() {
    if (_skipTimer != null) {
      _skipTimer!.cancel();
      _skipTimer = null;
    }
  }

  Future<void>? seekTo(Duration duration);

  void _skipToast(SegmentModel item) {
    if (autoPlay && Pref.blockToast) {
      _showBlockToast('已跳过${item.segmentType.shortTitle}片段');
    }
    if (isBlock && Pref.blockTrack) {
      SponsorBlock.viewedVideoSponsorTime(item.uuid);
    }
  }

  Future<void> onSkip(SegmentModel item, {bool isSkip = true}) async {
    try {
      await seekTo(Duration(milliseconds: item.segment.$2));
      if (isSkip) {
        _skipToast(item);
      } else {
        _showBlockToast('已跳至${item.segmentType.shortTitle}');
      }
    } catch (e) {
      if (kDebugMode) debugPrint('failed to skip: $e');
      if (isSkip) {
        _showBlockToast('${item.segmentType.shortTitle}片段跳过失败');
      } else {
        _showBlockToast('跳转失败');
      }
    }
  }

  void _showBlockToast(String msg) {
    SmartDialog.showToast(
      msg,
      alignment: isFullScreen ? const Alignment(0, 0.7) : null,
    );
  }

  void _showVoteDialog(SegmentModel segment) {
    showDialog(
      context: Get.context!,
      builder: (context) => SimpleDialog(
        clipBehavior: .hardEdge,
        contentPadding: const .symmetric(vertical: 10),
        children: [
          DialogOption(
            child: const Text('赞成票', style: TextStyle(fontSize: 14)),
            onPressed: () {
              Get.back();
              _doVote(segment.uuid, 1);
            },
          ),
          DialogOption(
            child: const Text('反对票', style: TextStyle(fontSize: 14)),
            onPressed: () {
              Get.back();
              _doVote(segment.uuid, 0);
            },
          ),
          DialogOption(
            child: const Text('更改类别', style: TextStyle(fontSize: 14)),
            onPressed: () {
              Get.back();
              _showCategoryDialog(segment);
            },
          ),
        ],
      ),
    );
  }

  void _doVote(String uuid, int type) => SponsorBlock.voteOnSponsorTime(
    uuid: uuid,
    type: type,
  ).then((i) => SmartDialog.showToast(i.isSuccess ? '投票成功' : '投票失败: $i'));

  void _showCategoryDialog(SegmentModel segment) {
    showDialog(
      context: Get.context!,
      builder: (context) => SimpleDialog(
        clipBehavior: .hardEdge,
        contentPadding: const .symmetric(vertical: 10),
        children: SegmentType.values
            .map(
              (item) => ListTile(
                dense: true,
                onTap: () {
                  Get.back();
                  SponsorBlock.voteOnSponsorTime(
                    uuid: segment.uuid,
                    category: item,
                  ).then((i) {
                    SmartDialog.showToast(
                      '类别更改${i.isSuccess ? '成功' : '失败: $i'}',
                    );
                  });
                },
                title: Text.rich(
                  TextSpan(
                    children: [
                      WidgetSpan(
                        alignment: PlaceholderAlignment.middle,
                        child: Container(
                          height: 10,
                          width: 10,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: blockConfig._getColor(item),
                          ),
                        ),
                        style: const TextStyle(fontSize: 14, height: 1),
                      ),
                      TextSpan(
                        text: ' ${item.title}',
                        style: const TextStyle(fontSize: 14, height: 1),
                      ),
                    ],
                  ),
                ),
              ),
            )
            .toList(),
      ),
    );
  }

  void showSBDetail() {
    showDialog(
      context: Get.context!,
      builder: (context) => SimpleDialog(
        clipBehavior: .hardEdge,
        contentPadding: const .symmetric(vertical: 10),
        children: _segmentList
            .map(
              (item) => ListTile(
                onTap: () {
                  Get.back();
                  if (isBlock) {
                    _showVoteDialog(item);
                  }
                },
                dense: true,
                title: Text.rich(
                  TextSpan(
                    children: [
                      WidgetSpan(
                        alignment: PlaceholderAlignment.middle,
                        child: Container(
                          height: 10,
                          width: 10,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: blockConfig._getColor(item.segmentType),
                          ),
                        ),
                        style: const TextStyle(fontSize: 14, height: 1),
                      ),
                      TextSpan(
                        text: ' ${item.segmentType.title}',
                        style: const TextStyle(fontSize: 14, height: 1),
                      ),
                    ],
                  ),
                ),
                contentPadding: const EdgeInsets.only(left: 16, right: 8),
                subtitle: Text(
                  '${DurationUtils.formatDuration(item.segment.$1 / 1000)} 至 ${DurationUtils.formatDuration(item.segment.$2 / 1000)}',
                  style: const TextStyle(fontSize: 13),
                ),
                trailing: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      item.skipType.label,
                      style: const TextStyle(fontSize: 13),
                    ),
                    if (item.segment.$2 != 0)
                      SizedBox(
                        width: 36,
                        height: 36,
                        child: IconButton(
                          tooltip: item.skipType == SkipType.showOnly
                              ? '跳至此片段'
                              : '跳过此片段',
                          onPressed: () {
                            Get.back();
                            onSkip(
                              item,
                              isSkip: item.skipType != SkipType.showOnly,
                            );
                          },
                          style: IconButton.styleFrom(
                            padding: EdgeInsets.zero,
                            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                          ),
                          icon: Icon(
                            item.skipType == SkipType.showOnly
                                ? Icons.my_location
                                : MdiIcons.debugStepOver,
                            size: 18,
                            color: ColorScheme.of(
                              context,
                            ).onSurface.withValues(alpha: 0.7),
                          ),
                        ),
                      )
                    else
                      const SizedBox(width: 10),
                  ],
                ),
              ),
            )
            .toList(),
      ),
    );
  }

  void cancelBlockListener() {
    if (_blockListener != null) {
      _blockListener!.cancel();
      _blockListener = null;
    }
  }

  void resetBlock() {
    cancelBlockListener();
    _planned = const [];
    _handled = const [];
    _lastSec = -1;
    videoLabel?.value = '';
    _segmentList.clear();
    segmentProgressList.clear();
  }

  Duration? getFirstSegment([int pos = 0]) {
    if (_planned.isEmpty) return null;
    final r = rust_sb.sponsorSkipFirstSegment(
      segments: _planned,
      handled: _handled,
      startMs: pos,
    );
    // Rust 按起点重排了片段（基线是原地排序），之后的判定按新顺序走。
    _planned = r.segments;
    _handled = r.handled;
    _segmentList
      ..clear()
      ..addAll(_planned.map(SegmentModel.fromPlanned));
    for (final i in r.skipped) {
      _skipToast(_segmentList[i]);
    }
    final start = r.startMs;
    return start == null ? null : Duration(milliseconds: start);
  }

  @override
  void onClose() {
    _stopSkipTimer();
    if (blockConfig.enableBlock) {
      resetBlock();
    }
    super.onClose();
  }
}
