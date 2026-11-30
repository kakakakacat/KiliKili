import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/pgc_review_type.dart';
import 'package:kilikili/models_new/pgc/pgc_index_condition/data.dart';
import 'package:kilikili/models_new/pgc/pgc_index_result/data.dart';
import 'package:kilikili/models_new/pgc/pgc_review/data.dart';
import 'package:kilikili/rust/api/pgc.dart' as rust_api;
import 'package:kilikili/rust/api/pgc_home.dart' as pgc_home;
import 'package:kilikili/rust/api/pgc_home.dart'
    show PgcHomeTab, PgcHomeTabInfo;
import 'package:kilikili/rust/api/write.dart' show WriteResult;
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/wbi_sign.dart';
import 'package:flutter/foundation.dart';

export 'package:kilikili/rust/api/pgc.dart'
    show
        PgcConditionFilter,
        PgcConditionOrder,
        PgcConditionValue,
        PgcIndexItem,
        PgcRankItem,
        PgcReviewAuthor,
        PgcReviewItem,
        PgcBriefImage,
        PgcCooperator,
        PgcEpisode,
        PgcReviewStat,
        PgcSeasonBrief,
        PgcSeasonDetail,
        PgcSeasonStat,
        PgcSection,
        PgcUpInfo,
        PgcUserStatus,
        SeasonStatus,
        TimelineDay,
        TimelineEpisode;
export 'package:kilikili/rust/api/pgc_home.dart'
    show PgcHomeTab, PgcHomeTabInfo;

/// PGC 的取数路径（S10 第一批 / issue #60）。**typed 直连**。
///
/// ## 覆盖范围
///
/// 索引结果、索引筛选条件、「番剧索引」入口、放送时间表、短评/长评列表、
/// 追番状态、两种排行榜。
///
/// 第二批补上了番剧与课堂详情（`pgcInfo` / `pugvInfo`）。
///
/// **不在这里**：短评的五个写操作仍走 `lib/http/pgc.dart`，归
/// ADR-013（#50）。
///
/// ## 没有降级开关
///
/// typed 直连删掉了 Dart 原实现（ADR-011 决策四已定为 A）。`RustCore`
/// 未就绪时这些页面整体不可用，表现为「取不到数据」而不是崩溃。
///
/// ## 账号按接口分两个桶
///
/// 索引与两种排行归 `AccountType.recommend`，时间表、评论、追番状态没有
/// 列进 `bili_domain::account` 的接口表、落到默认的 `main`。这里一律用
/// [RustRequest.accountFor] 按 path 查表，不硬编码——横跨两个桶时硬编码
/// 迟早错一个，而错了不会报错，只会悄悄换一批数据。
abstract final class RustPgc {
  /// 与基线 `BaseOptions` 一致的超时（`lib/http/init.dart`）。
  static const int _timeoutMs = 10000;

  static const String _notReady = 'Rust Core 未就绪，该功能不可用';

  /// 组装一次请求的上下文。`mixinKey` 为空串表示这条接口不签名。
  /// [write] 为 true 时带上 csrf。只读路径一律不带——凭据少走一段就少一处
  /// 泄漏面，而且「这条是不是写操作」在调用点一眼看得见（ADR-013 决策四）。
  static Future<rust_api.PgcContext> _context({
    required String path,
    String mixinKey = '',
    bool write = false,
  }) async {
    final account = RustRequest.accountFor(path);
    return rust_api.PgcContext(
      baseUrl: HttpString.apiBaseUrl,
      cookie: await RustRequest.cookieFor(account, path),
      csrf: write ? RustRequest.csrfFor(account) : null,
      headers: RustRequest.headersFor(account),
      mixinKey: mixinKey,
      wts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
      timeoutMs: BigInt.from(_timeoutMs),
      transport: RustTransport.current(),
    );
  }

  /// 失败一律转成 `Error`，不抛异常。
  ///
  /// `Error` 是 `LoadingState<Never>`，能赋给任何 `LoadingState<T>`。
  static Error _failure(String? detail, int? code) =>
      Error(detail ?? '请求失败', code: code);

  // ------------------------------------------------- 短评的写操作（#60）

  /// 给一条短评点赞。
  ///
  /// **失败不自动重发。** 基线的请求里没有状态位，从调用点看不出服务端是
  /// 「置为」还是「切换」，Rust 侧因此按更保守的切换处理（ADR-013 定级为
  /// 可判定）：失败了由用户看着列表里的赞踩状态决定要不要再点一次。
  static Future<LoadingState<void>> reviewLike({
    required int mediaId,
    required int reviewId,
  }) => _review(
    '短评点赞',
    Api.pgcReviewLike,
    (context) => rust_api.pgcReviewLike(
      context: context,
      mediaId: mediaId,
      reviewId: reviewId,
    ),
  );

  /// 给一条短评点踩。与点赞只有路径不同，见 [reviewLike]。
  static Future<LoadingState<void>> reviewDislike({
    required int mediaId,
    required int reviewId,
  }) => _review(
    '短评点踩',
    Api.pgcReviewDislike,
    (context) => rust_api.pgcReviewDislike(
      context: context,
      mediaId: mediaId,
      reviewId: reviewId,
    ),
  );

  /// 发表一条短评。
  ///
  /// **绝不自动重发**（ADR-013 定级为不可重发）：重发 = 用户看得见的两条
  /// 相同短评。`shareFeed` 为 false 时整个字段都不发，与基线一致。
  static Future<LoadingState<void>> reviewPost({
    required int mediaId,
    required int score,
    required String content,
    bool shareFeed = false,
  }) => _review(
    '发表短评',
    Api.pgcReviewPost,
    (context) => rust_api.pgcReviewPost(
      context: context,
      mediaId: mediaId,
      score: score,
      content: content,
      shareFeed: shareFeed,
    ),
  );

  /// 修改一条已有的短评。带 `reviewId`，是置为语义。
  static Future<LoadingState<void>> reviewModify({
    required int mediaId,
    required int reviewId,
    required int score,
    required String content,
  }) => _review(
    '修改短评',
    Api.pgcReviewMod,
    (context) => rust_api.pgcReviewModify(
      context: context,
      mediaId: mediaId,
      reviewId: reviewId,
      score: score,
      content: content,
    ),
  );

  /// 删除一条短评。
  static Future<LoadingState<void>> reviewDel({
    required int mediaId,
    required int reviewId,
  }) => _review(
    '删除短评',
    Api.pgcReviewDel,
    (context) => rust_api.pgcReviewDel(
      context: context,
      mediaId: mediaId,
      reviewId: reviewId,
    ),
  );

  /// 五条短评写操作共用的壳：建带 csrf 的上下文、把结果折成 `LoadingState`。
  ///
  /// 抽出来不是为了少打字，是因为五处各抄一遍 `errorKind == null` 判断的话，
  /// 抄错一处的表现是「失败被当成了成功」——而那正是写操作最不该出的错。
  static Future<LoadingState<void>> _review(
    String what,
    String path,
    Future<WriteResult> Function(rust_api.PgcContext) call,
  ) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await call(await _context(path: path, write: true));
      // 显式标注类型：三元两支的最小公共类型推不出 `LoadingState<void>`，
      // 分析器会怀疑返回值是个没 await 的 Future（unawaited_return_in_try_block）。
      final LoadingState<void> state = result.errorKind == null
          ? const Success(null)
          : _failure(result.errorDetail, result.errorCode);
      return state;
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] $what 出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 取番剧或课堂详情。
  ///
  /// `pugv` 为真时走 `pugvInfo`（载荷在 `data`），否则走 `pgcInfo`
  /// （载荷在 `result`）。两条接口的响应结构相同，只有载荷键不同。
  ///
  /// `seasonId` 与 `epId` 至少要给一个，两个都缺时 Rust 侧不发请求，
  /// 直接回一个 protocol 错误。
  static Future<LoadingState<rust_api.PgcSeasonDetail>> seasonDetail({
    required bool pugv,
    int? seasonId,
    int? epId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final path = pugv ? Api.pugvInfo : Api.pgcInfo;
    try {
      final context = await _context(path: path);
      final res = pugv
          ? await rust_api.fetchPugvSeasonDetail(
              context: context,
              seasonId: seasonId,
              epId: epId,
            )
          : await rust_api.fetchPgcSeasonDetail(
              context: context,
              seasonId: seasonId,
              epId: epId,
            );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(data);
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取番剧详情出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 取一页索引结果。
  ///
  /// `params` 是用户在筛选面板里选中的键值对，取值来自
  /// [indexCondition] 返回的 `keyword`，原样透传。
  static Future<LoadingState<PgcIndexResult>> indexResult({
    required int page,
    required Map<String, dynamic> params,
    Object? seasonType,
    Object? type,
    Object? indexType,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final res = await rust_api.fetchPgcIndex(
        context: await _context(path: Api.pgcIndexResult),
        query: rust_api.PgcIndexQuery(
          page: page,
          // 基线把 params 整个摊进查询串，值可能是 int 也可能是 String。
          filters: params.entries.map((e) => (e.key, '${e.value}')).toList(),
          seasonType: _asInt(seasonType),
          type: _asInt(type),
          indexType: _asInt(indexType),
        ),
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(
        PgcIndexResult(hasNext: data.hasNext, list: data.list),
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取 PGC 索引出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 取索引的筛选条件与排序方式。
  static Future<LoadingState<PgcIndexConditionData>> indexCondition({
    Object? seasonType,
    required Object type,
    Object? indexType,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final res = await rust_api.fetchPgcIndexCondition(
        context: await _context(path: Api.pgcIndexCondition),
        seasonType: _asInt(seasonType),
        type: _asInt(type) ?? 1,
        indexType: _asInt(indexType),
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(
        PgcIndexConditionData(filter: data.filter, order: data.order),
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取 PGC 筛选条件出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 「番剧索引」入口。那十几个表示「不限」的 `-1` 由 Rust 侧补齐。
  static Future<LoadingState<List<rust_api.PgcIndexItem>?>> index({
    int? page,
    int? indexType,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final res = await rust_api.fetchPgcDefaultIndex(
        context: await _context(path: Api.pgcIndexResult),
        page: page,
        indexType: indexType,
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(data.list);
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取番剧索引出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 取首页「番剧」标签的追番时间表。番剧、国创两条在 Rust 里并发取、
  /// 合成一条（`bili_api::pgc::fetch_home_timeline`，#343）；查哪两类、
  /// 前后几天也在那边，这里不传。
  static Future<LoadingState<List<rust_api.TimelineDay>?>>
  homeTimeline() async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final res = await rust_api.fetchPgcHomeTimeline(
        context: await _context(path: Api.pgcTimeline),
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(data);
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取追番时间表出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 首页某个 PGC 标签按协议要用的取值（`bili_domain::pgc_home`，#343）。
  ///
  /// Rust Core 未就绪时给一组占位值：那时这一页的每个请求本来也发不出去
  /// （见 [_notReady]），取值无意义；刻意不在 Dart 抄一份真表兜底，否则
  /// 又回到两处各维护一份。`hasTimeline: false` 只是不露出一块必错的区域。
  static PgcHomeTabInfo tabInfo(PgcHomeTab tab) => RustCore.isReady
      ? pgc_home.pgcHomeTabInfo(tab: tab)
      : const PgcHomeTabInfo(followType: 0, hasTimeline: false);

  /// 取一页短评或长评。
  static Future<LoadingState<PgcReviewData>> review({
    required PgcReviewType type,
    required Object mediaId,
    int sort = 0,
    String? next,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final res = await rust_api.fetchPgcReviews(
        context: await _context(path: type.api),
        long: type == PgcReviewType.long,
        mediaId: _asInt(mediaId) ?? 0,
        sort: sort,
        cursor: next,
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(
        PgcReviewData(list: data.list, next: data.next, count: data.count),
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取 PGC 评论出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 取追番状态。
  static Future<LoadingState<rust_api.SeasonStatus>> seasonStatus(
    Object seasonId,
  ) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final res = await rust_api.fetchSeasonStatus(
        context: await _context(path: Api.seasonStatus),
        seasonId: _asInt(seasonId) ?? 0,
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(data);
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取追番状态出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 取排行榜。`season` 为真走 season 变体，否则走 web 变体。
  ///
  /// 两条都要 WBI 签名，拿不到 key 就别发请求——基线会用空串继续签名并
  /// 换回一个业务错误码，那只是把失败推后，还更难诊断。
  static Future<LoadingState<List<rust_api.PgcRankItem>?>> rank({
    required bool season,
    int day = 3,
    required int seasonType,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final mixinKey = await WbiSign.getWbiKeys();
      if (mixinKey.isEmpty) return const Error('WBI 密钥获取失败，请稍后重试');

      final res = await rust_api.fetchPgcRank(
        context: await _context(
          path: season ? Api.pgcSeasonRank : Api.pgcRank,
          mixinKey: mixinKey,
        ),
        season: season,
        day: day,
        seasonType: seasonType,
      );
      final data = res.data;
      if (data == null) return _failure(res.errorDetail, res.errorCode);
      return Success(data);
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取 PGC 排行出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 基线这几个参数的类型是 `dynamic`，实际传进来的有 `int` 也有
  /// `String`。统一折成 `int?`，折不出来按空处理——可选参数为空就是
  /// 「不传」，与基线 `'key': ?value` 的语义一致。
  static int? _asInt(Object? value) => switch (value) {
    int v => v,
    String v => int.tryParse(v),
    num v => v.toInt(),
    _ => null,
  };
}
