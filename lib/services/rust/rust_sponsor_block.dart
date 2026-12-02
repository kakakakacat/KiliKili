import 'package:kilikili/build_config.dart';
import 'package:kilikili/common/constants.dart';
import 'package:kilikili/rust/api/sponsor_block.dart' as rust_api;
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:flutter/foundation.dart';

export 'package:kilikili/rust/api/sponsor_block.dart'
    show
        SkipSegment,
        SkipSegmentsResult,
        SponsorNewSegment,
        SponsorStatusResult,
        SponsorTextResult,
        SponsorUserInfo,
        SponsorUserInfoResult;

/// SponsorBlock 的取数路径。**typed 直连的样板**（issue #64 / EPIC #67）。
///
/// 与此前七条路径的区别：这里不返回 JSON 字符串、Dart 侧也不再有一份
/// 规范化器与还原器——Rust 直接给出 typed 结构，调用点消费它。
///
/// ## 没有降级开关，这是有意的
///
/// 往返模式下每条路径都配一个 `rust.*` 开关，失败就走 Dart 原实现。
/// typed 直连**删掉了 Dart 原实现**，降级无处可去：`lib/http/sponsor_block.dart`
/// 已整个删除（只读接口随 #64、写接口随 #388、绑定 YouTube 视频随 #531）。
///
/// 代价写在明处：`RustCore` 未就绪时（原生库没打进产物）本功能整体不可用，
/// 表现为"查不到片段"，而不是崩溃。这是 typed 直连的固有取舍，已作为
/// ADR-011（#48）的待决项提出。
///
/// ## 设置按请求传入
///
/// 服务器地址来自用户设置（`Pref.blockServer`），与 Cookie 同理：真相源
/// 留在 Dart，Rust 不存。
abstract final class RustSponsorBlock {
  /// 与基线一致的超时。
  static const int _timeoutMs = 10000;

  static rust_api.SponsorBlockContext _context() =>
      rust_api.SponsorBlockContext(
        baseUrl: Pref.blockServer,
        // 上游 wiki 要求的公用参数；基线在 debug 构建下不带，保持一致。
        headers: kDebugMode
            ? const []
            : [
                ('origin', Constants.appName),
                ('x-ext-version', BuildConfig.versionName),
              ],
        timeoutMs: BigInt.from(_timeoutMs),
        transport: RustTransport.current(),
      );

  /// Rust 未就绪时的统一结果：不抛异常，调用点照常走失败分支。
  static const String _notReady = 'Rust Core 未就绪，跳过片段功能不可用';

  /// 取一个视频的可跳过片段。
  ///
  /// `errorCode == 404` 表示这个视频没有片段，调用点应当静默处理。
  static Future<rust_api.SkipSegmentsResult> getSkipSegments({
    required String bvid,
    required int cid,
  }) async {
    if (!RustCore.isReady) {
      return const rust_api.SkipSegmentsResult(
        errorKind: 'storage',
        errorDetail: _notReady,
      );
    }
    try {
      return await rust_api.fetchSkipSegments(
        context: _context(),
        bvid: bvid,
        cid: cid,
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取跳过片段出错: $e\n$st');
      return rust_api.SkipSegmentsResult(
        errorKind: 'protocol',
        errorDetail: '$e',
      );
    }
  }

  /// 取提交者统计。
  static Future<rust_api.SponsorUserInfoResult> userInfo(
    List<String> values, {
    String? userId,
  }) async {
    if (!RustCore.isReady) {
      return const rust_api.SponsorUserInfoResult(
        errorKind: 'storage',
        errorDetail: _notReady,
      );
    }
    try {
      return await rust_api.fetchSponsorUserInfo(
        context: _context(),
        userId: userId ?? Pref.blockUserID,
        values: values,
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取提交者统计出错: $e\n$st');
      return rust_api.SponsorUserInfoResult(
        errorKind: 'protocol',
        errorDetail: '$e',
      );
    }
  }

  /// 服务器是否在线。
  static Future<bool> uptimeStatus() async {
    if (!RustCore.isReady) return false;
    try {
      return (await rust_api.fetchSponsorUptime(context: _context())).ok;
    } catch (e) {
      if (kDebugMode) debugPrint('[rust] 探测服务器状态出错: $e');
      return false;
    }
  }

  /// 查稿件绑定的 YouTube 视频 id。
  static Future<rust_api.SponsorTextResult> getPortVideo({
    required String bvid,
    required int cid,
  }) async {
    if (!RustCore.isReady) {
      return const rust_api.SponsorTextResult(
        errorKind: 'storage',
        errorDetail: _notReady,
      );
    }
    try {
      return await rust_api.fetchPortVideo(
        context: _context(),
        bvid: bvid,
        cid: cid,
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 查绑定视频出错: $e\n$st');
      return rust_api.SponsorTextResult(
        errorKind: 'protocol',
        errorDetail: '$e',
      );
    }
  }
  // ---- 写接口（#388）。不需要 B 站登录，身份是本地的 `Pref.blockUserID`。----

  static Future<rust_api.SponsorStatusResult> _status(
    String what,
    Future<rust_api.SponsorStatusResult> Function() call,
  ) async {
    if (!RustCore.isReady) {
      return const rust_api.SponsorStatusResult(
        ok: false,
        errorKind: 'storage',
        errorDetail: _notReady,
      );
    }
    try {
      return await call();
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] $what出错: $e\n$st');
      return rust_api.SponsorStatusResult(
        ok: false,
        errorKind: 'protocol',
        errorDetail: '$e',
      );
    }
  }

  /// 给片段投赞成（`up`）或反对票。
  static Future<rust_api.SponsorStatusResult> vote(String uuid, bool up) =>
      _status(
        '投票',
        () => rust_api.sponsorVote(
          context: _context(),
          uuid: uuid,
          userId: Pref.blockUserID,
          up: up,
        ),
      );

  /// 投票把片段改成 `category` 分类。
  static Future<rust_api.SponsorStatusResult> changeCategory(
    String uuid,
    String category,
  ) => _status(
    '更改类别',
    () => rust_api.sponsorChangeCategory(
      context: _context(),
      uuid: uuid,
      userId: Pref.blockUserID,
      category: category,
    ),
  );

  /// 上报一次跳过。调用点按「跳过计数上报」开关决定调不调。
  static Future<rust_api.SponsorStatusResult> reportViewed(String uuid) =>
      _status(
        '跳过上报',
        () => rust_api.sponsorReportViewed(context: _context(), uuid: uuid),
      );

  /// 提交片段。成功时 `data` 是服务端回传的新片段。
  static Future<rust_api.SkipSegmentsResult> postSegments({
    required String bvid,
    required int cid,
    required double videoDuration,
    required List<rust_api.SponsorNewSegment> segments,
  }) async {
    if (!RustCore.isReady) {
      return const rust_api.SkipSegmentsResult(
        errorKind: 'storage',
        errorDetail: _notReady,
      );
    }
    try {
      return await rust_api.sponsorPostSegments(
        context: _context(),
        submission: rust_api.SponsorSubmission(
          bvid: bvid,
          cid: cid,
          userId: Pref.blockUserID,
          // 基线：debug 构建带浏览器 UA，release 带「应用名/版本」。
          userAgent: kDebugMode
              ? Constants.userAgent
              : '${Constants.appName}/${BuildConfig.versionName}',
          videoDurationSec: videoDuration,
          segments: segments,
        ),
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 提交片段出错: $e\n$st');
      return rust_api.SkipSegmentsResult(
        errorKind: 'protocol',
        errorDetail: '$e',
      );
    }
  }

  // ---- 搬运视频同步（#531）----

  /// 链接里的 YouTube 视频 id；不是 YouTube 视频链接（或 Rust 未就绪）时为
  /// null，调用点照旧打开链接。
  static String? youtubeId(String url) {
    if (!RustCore.isReady) return null;
    try {
      return rust_api.sponsorYoutubeId(url: url);
    } catch (e) {
      if (kDebugMode) debugPrint('[rust] 识别 YouTube 链接出错: $e');
      return null;
    }
  }

  /// 把稿件绑定到 YouTube 视频。成功时 `data` 是服务端给的 UUID。
  /// `durationMs` 是稿件时长（毫秒），Rust 按基线四舍五入成秒。
  static Future<rust_api.SponsorTextResult> postPortVideo({
    required String bvid,
    required int cid,
    required String ytbId,
    required int durationMs,
  }) async {
    if (!RustCore.isReady) {
      return const rust_api.SponsorTextResult(
        errorKind: 'storage',
        errorDetail: _notReady,
      );
    }
    try {
      return await rust_api.sponsorPostPortVideo(
        context: _context(),
        bvid: bvid,
        cid: cid,
        ytbId: ytbId,
        userId: Pref.blockUserID,
        durationMs: durationMs,
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 绑定搬运视频出错: $e\n$st');
      return rust_api.SponsorTextResult(
        errorKind: 'protocol',
        errorDetail: '$e',
      );
    }
  }
}
