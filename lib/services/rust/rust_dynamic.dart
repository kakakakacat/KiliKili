import 'package:kilikili/common/constants.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:kilikili/http/api.dart';
import 'package:kilikili/rust/api/article.dart' as article_api;
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/rust/api/dyn_feed.dart' as feed_api;
import 'package:kilikili/rust/api/dyn_list.dart' as list_api;
import 'package:kilikili/rust/api/dyn_read.dart' as read_api;
import 'package:kilikili/rust/api/dynamic.dart' as api;
import 'package:kilikili/rust/api/write.dart' show WriteResult;
import 'package:kilikili/services/rust/rust_grpc.dart';
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/wbi_sign.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/accounts/account.dart';

/// 动态接口的 typed Rust 入口。gRPC 凭据只在请求时传入 Rust。
abstract final class RustDynamic {
  static Future<api.VoteInfoResult> voteInfo({required int voteId}) async {
    if (!RustCore.isReady) {
      return const api.VoteInfoResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.voteInfo(
        context: await _writeContext(Api.voteInfo),
        voteId: voteId,
      );
    } catch (_) {
      return const api.VoteInfoResult(
        errorKind: 'protocol',
        errorDetail: '投票信息请求未完成',
      );
    }
  }

  static Future<api.VoteInfoResult> doVote({
    required int voteId,
    required List<int> votes,
    required bool anonymous,
    int? dynamicId,
    int? voterUid,
  }) async {
    if (!RustCore.isReady) {
      return const api.VoteInfoResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.doVote(
        context: await _writeContext(Api.doVote),
        voteId: voteId,
        votes: votes,
        anonymous: anonymous,
        dynamicId: dynamicId,
        voterUid: voterUid,
      );
    } catch (_) {
      return const api.VoteInfoResult(
        errorKind: 'protocol',
        errorDetail: '投票提交请求未完成',
      );
    }
  }

  static Future<api.VoteIdResult> saveVote({
    required api.VoteInfoData info,
    required bool update,
  }) async {
    if (!RustCore.isReady) {
      return const api.VoteIdResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.saveVote(
        context: await _writeContext(update ? Api.updateVote : Api.createVote),
        info: info,
        update: update,
      );
    } catch (_) {
      return const api.VoteIdResult(
        errorKind: 'protocol',
        errorDetail: '投票保存请求未完成',
      );
    }
  }

  static Future<api.FolloweeVotesResult> followeeVotes({
    required int voteId,
  }) async {
    if (!RustCore.isReady) {
      return const api.FolloweeVotesResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.followeeVotes(
        context: await _writeContext(
          Api.followeeVotes,
          baseUrl: HttpString.tUrl,
        ),
        voteId: voteId,
      );
    } catch (_) {
      return const api.FolloweeVotesResult(
        errorKind: 'protocol',
        errorDetail: '关注者投票请求未完成',
      );
    }
  }

  static Future<api.ReserveInfoResult> reserveInfo({required int sid}) async {
    if (!RustCore.isReady) {
      return const api.ReserveInfoResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.reserveInfo(
        context: await _writeContext(Api.reserveInfo),
        sid: sid,
      );
    } catch (_) {
      return const api.ReserveInfoResult(
        errorKind: 'protocol',
        errorDetail: '预约信息请求未完成',
      );
    }
  }

  static Future<api.ReserveIdResult> createReserve({
    required int subType,
    required String title,
    required int start,
  }) async {
    if (!RustCore.isReady) {
      return const api.ReserveIdResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.createReserve(
        context: await _writeContext(Api.createReserve),
        subType: subType,
        title: title,
        start: start,
      );
    } catch (_) {
      return const api.ReserveIdResult(
        errorKind: 'protocol',
        errorDetail: '创建预约请求未完成',
      );
    }
  }

  static Future<api.ReserveIdResult> updateReserve({
    required int sid,
    required int subType,
    required String title,
    required int start,
  }) async {
    if (!RustCore.isReady) {
      return const api.ReserveIdResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.updateReserve(
        context: await _writeContext(Api.updateReserve),
        sid: sid,
        subType: subType,
        title: title,
        start: start,
      );
    } catch (_) {
      return const api.ReserveIdResult(
        errorKind: 'protocol',
        errorDetail: '更新预约请求未完成',
      );
    }
  }

  static Future<api.ReserveActionResult> dynReserve({
    required int? reserveId,
    required int? status,
    required String dynamicId,
    required int? total,
  }) async {
    if (!RustCore.isReady) {
      return const api.ReserveActionResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.dynReserve(
        context: await _writeContext(Api.dynReserve),
        reserveId: reserveId,
        status: status,
        dynamicId: dynamicId,
        total: total,
      );
    } catch (_) {
      return const api.ReserveActionResult(
        errorKind: 'protocol',
        errorDetail: '动态预约请求未完成',
      );
    }
  }

  static Future<WriteResult> privatePubSetting({
    required Object dynamicId,
    int? dynType,
    required String action,
  }) async {
    if (!RustCore.isReady) {
      return const WriteResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.privatePubSetting(
        context: await _writeContext(Api.dynPrivatePubSetting),
        dynamicId: dynamicId.toString(),
        dynType: dynType,
        action: action,
      );
    } catch (_) {
      return const WriteResult(
        errorKind: 'protocol',
        errorDetail: '动态私密设置请求未完成',
      );
    }
  }

  static Future<api.DynamicWriteContext> _writeContext(
    String endpoint, {
    bool referer = false,
    String? baseUrl,
  }) async {
    final account = RustRequest.accountFor(endpoint);
    return api.DynamicWriteContext(
      baseUrl: baseUrl ?? HttpString.apiBaseUrl,
      cookie: await RustRequest.cookieFor(account, endpoint),
      csrf: RustRequest.csrfFor(account),
      headers: [
        ...RustRequest.headersFor(account),
        if (referer) ('referer', HttpString.dynamicShareBaseUrl),
      ],
      timeoutMs: BigInt.from(10000),
      transport: RustTransport.current(),
    );
  }

  static Future<WriteResult> thumb({
    required String? dynamicId,
    required int up,
  }) async {
    if (!RustCore.isReady) {
      return const WriteResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    if (dynamicId == null) {
      return const WriteResult(errorKind: 'protocol', errorDetail: '动态 id 缺失');
    }
    try {
      return await api.thumbDynamic(
        context: await _writeContext(Api.thumbDynamic, referer: true),
        dynamicId: dynamicId,
        up: up,
      );
    } catch (_) {
      return const WriteResult(errorKind: 'protocol', errorDetail: '动态点赞请求未完成');
    }
  }

  static Future<WriteResult> top({
    required Object dynamicId,
    required bool setTop,
  }) async {
    if (!RustCore.isReady) {
      return const WriteResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪',
      );
    }
    try {
      return await api.topDynamic(
        context: await _writeContext(setTop ? Api.setTopDyn : Api.rmTopDyn),
        dynamicId: dynamicId.toString(),
        setTop: setTop,
      );
    } catch (_) {
      return const WriteResult(errorKind: 'protocol', errorDetail: '动态置顶请求未完成');
    }
  }

  static Future<api.LikeListResult> likeList({
    required String dynamicId,
    int? uidOffset,
    required int page,
  }) async {
    if (!RustCore.isReady) {
      return const api.LikeListResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪，动态点赞列表暂不可用',
      );
    }
    try {
      return await api.fetchLikeList(
        context: RustGrpc.context(),
        dynamicId: dynamicId,
        uidOffset: uidOffset,
        page: page,
      );
    } catch (_) {
      return const api.LikeListResult(
        errorKind: 'protocol',
        errorDetail: '动态点赞列表请求未完成',
      );
    }
  }

  static Future<api.DynRedResult> dynRed() async {
    if (!RustCore.isReady) {
      return const api.DynRedResult(
        errorKind: 'storage',
        errorDetail: 'Rust Core 未就绪，动态红点暂不可用',
      );
    }
    try {
      return await api.fetchDynRed(context: RustGrpc.context());
    } catch (_) {
      return const api.DynRedResult(
        errorKind: 'protocol',
        errorDetail: '动态红点请求未完成',
      );
    }
  }

  // ======================================== S5 续单第一批（issue #150）

  /// 本批几条只读接口的上下文。与 [_writeContext] 分开：它们一个 csrf
  /// 都不要，合用一个等于每个调用点都要答一遍「这里要不要传 csrf」。
  static Future<api.DynamicReadContext> _readContext(
    String endpoint, {
    String? baseUrl,
    String mixinKey = '',
    bool app = false,
    Account? account,
  }) async {
    final selectedAccount = account ?? RustRequest.accountFor(endpoint);
    return api.DynamicReadContext(
      baseUrl: baseUrl ?? HttpString.apiBaseUrl,
      cookie: app
          ? null
          : await RustRequest.cookieFor(selectedAccount, endpoint),
      headers: RustRequest.headersFor(selectedAccount),
      timeoutMs: BigInt.from(10000),
      transport: RustTransport.current(),
      mixinKey: mixinKey,
      wts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
    );
  }

  /// 取 WBI mixin key。拿不到就别发请求——基线会用空串继续签名并换回一个
  /// 业务错误码，那只是把失败推后，还更难诊断。
  static Future<String?> _mixinKey() async {
    final key = await WbiSign.getWbiKeys();
    return key.isEmpty ? null : key;
  }

  /// 专栏阅读页的计数与收藏态。
  static Future<LoadingState<api.ArticleInfoData>> articleInfo({
    required String cvId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await _mixinKey();
    if (mixinKey == null) return const Error('WBI 签名密钥获取失败');
    try {
      final result = await api.articleInfo(
        context: await _readContext(Api.articleInfo, mixinKey: mixinKey),
        cvId: cvId,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('专栏信息', e, st);
    }
  }

  /// 文集。
  static Future<LoadingState<api.ArticleListData>> articleList({
    required String id,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await api.articleList(
        context: await _readContext(Api.articleList),
        id: id,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('文集', e, st);
    }
  }

  /// 图文详情（#487）。正文已在 Rust 统一成块；`rawJson` 过渡用，见
  /// `OpusDetailData.rawJson`。
  static Future<LoadingState<article_api.OpusDetailData>> opusDetail({
    required String opusId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await _mixinKey();
    if (mixinKey == null) return const Error('WBI 签名密钥获取失败');
    try {
      final result = await article_api.opusDetail(
        context: await _readContext(Api.opusDetail, mixinKey: mixinKey),
        opusId: opusId,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('图文详情', e, st);
    }
  }

  /// 专栏详情（#487）。图文段落 / `ops` / 老专栏 HTML 都已在 Rust 转成块。
  static Future<LoadingState<article_api.ArticleViewData>> articleView({
    required String cvId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await _mixinKey();
    if (mixinKey == null) return const Error('WBI 签名密钥获取失败');
    try {
      final result = await article_api.articleView(
        context: await _readContext(Api.articleView, mixinKey: mixinKey),
        cvId: cvId,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('专栏详情', e, st);
    }
  }

  /// 动态富文本点击时按需取图片列表。
  static Future<LoadingState<api.DynPicPageData>> dynPic({
    required Object id,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await api.dynPic(
        context: await _readContext(Api.dynPic),
        id: id.toString(),
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('动态图片', e, st);
    }
  }

  /// 话题页顶部。**走 app 网关**，与其余几条不同域名。
  static Future<LoadingState<api.TopicTopData>> topicTop({
    required String topicId,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final account = RustRequest.accountFor(Api.topicTop);
      final result = await api.topicTop(
        context: await _readContext(
          Api.topicTop,
          baseUrl: HttpString.appBaseUrl,
          app: true,
          account: account,
        ),
        topicId: topicId,
        accessKey: account.accessKey,
        appkey: Constants.appKey,
        appsec: Constants.appSec,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('话题顶部', e, st);
    }
  }

  /// 推荐话题。
  static Future<LoadingState<List<api.TopicItemData>>> topicRcmd({
    int pageSize = 25,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await api.topicRcmd(
        context: await _readContext(Api.dynTopicRcmd),
        pageSize: pageSize,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('推荐话题', e, st);
    }
  }

  /// 动态页顶部的部落气泡。
  static Future<LoadingState<api.BubbleData>> bubble({
    required String tribeId,
    String? categoryId,
    int? sortType,
    required int page,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await api.bubble(
        context: await _readContext(Api.bubble),
        tribeId: tribeId,
        categoryId: categoryId,
        sortType: sortType,
        page: page,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('部落气泡', e, st);
    }
  }

  /// 发布页的话题搜索。**走 app 网关。**
  ///
  /// 本属搜索那一族，拉进本批是因为它是 `TopicItem` 的第二个生产者，
  /// 见 Rust 侧注释（#150 / ADR-011 补充十二）。
  static Future<LoadingState<api.TopicPubSearchData>> topicPubSearch({
    required String keywords,
    String content = '',
    required int pageNum,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final account = RustRequest.accountFor(Api.topicPubSearch);
      final result = await api.topicPubSearch(
        context: await _readContext(
          Api.topicPubSearch,
          baseUrl: HttpString.appBaseUrl,
          app: true,
          account: account,
        ),
        keywords: keywords,
        content: content,
        pageNum: pageNum,
        accessKey: account.accessKey,
        appkey: Constants.appKey,
        appsec: Constants.appSec,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('话题搜索', e, st);
    }
  }

  // ======================================== 关注动态流（#485）

  /// 关注动态流（`/x/polymer/web-dynamic/v1/feed/all`）。屏蔽词 / 带货 /
  /// 临时屏蔽的过滤与「整页被滤光就续取下一页」都在 Rust
  /// （`bili_domain::dyn_card`）；这里只把设置项按参数传过去。
  ///
  /// [tab] 是 `DynamicsTabType.index`，顺序与 Rust `DynTab` 一致。
  static Future<LoadingState<feed_api.DynFeedData>> followFeed({
    required int tab,
    int? hostMid,
    String? offset,
    required String banWord,
    required bool antiGoods,
    Iterable<int> tempBanned = const [],
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await feed_api.followFeed(
        context: await _readContext(Api.followDynamic),
        query: feed_api.DynFeedQuery(
          tab: tab,
          hostMid: hostMid,
          offset: offset,
          banWord: banWord,
          antiGoods: antiGoods,
          tempBanned: Int64List.fromList(tempBanned.toList()),
        ),
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('关注动态', e, st);
    }
  }

  // ======================================== 横条、详情、空间动态（#486）

  /// UP 主横条的下一页。首屏 / 翻页 / 到底 / 去重都在 Rust
  /// （`bili_domain::dyn_up`）；[cursor] 由 [read_api.dynUpCursorNew] 起头，
  /// 之后用上一次返回的 `cursor` 原样传回。已到底时返回 `Success(null)`。
  static Future<LoadingState<read_api.DynUpPanelData?>> upPanel({
    required read_api.DynUpCursor cursor,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await read_api.dynUpPanel(
        context: await _readContext(Api.followUp),
        cursor: cursor,
        vmid: Accounts.main.mid,
      );
      if (result.errorKind != null) {
        return Error(
          result.errorDetail ?? '请求失败',
          code: result.errorCode,
        );
      }
      return Success(result.data);
    } catch (e, st) {
      return _crashed('UP 主横条', e, st);
    }
  }

  /// 动态详情。按 [id]，或按 [rid] + [type] 取。
  ///
  /// [clearCookie] 对应基线 `ReplyHttp.options`：不带 Cookie、不带账号头、
  /// 不带 csrf——发布后的「反诈」自检要看的是匿名视角。
  static Future<LoadingState<read_api.DynDetailData>> detail({
    Object? id,
    Object? rid,
    int? type,
    bool clearCookie = false,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await read_api.dynDetail(
        context: clearCookie
            ? _anonymousReadContext()
            : await _readContext(Api.dynamicDetail),
        query: read_api.DynDetailQuery(
          id: id?.toString(),
          rid: rid?.toString(),
          dynType: type,
          csrf: !clearCookie && Accounts.main.isLogin
              ? RustRequest.csrfFor(Accounts.main)
              : null,
        ),
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('动态详情', e, st);
    }
  }

  /// 刻意匿名的只读上下文，照抄基线 `ReplyHttp.options` 的结果（同
  /// `RustReply._anonymousContext`）：`NoAccount` 让拦截器整段跳过，所以
  /// 连 `referer` 都没有。
  static api.DynamicReadContext _anonymousReadContext() =>
      api.DynamicReadContext(
        baseUrl: HttpString.apiBaseUrl,
        cookie: null,
        headers: [
          ('user-agent', 'Dart/3.6 (dart:io)'),
          ('accept-encoding', 'br,gzip'),
          for (final e in Constants.baseHeaders.entries) (e.key, e.value),
        ],
        timeoutMs: BigInt.from(10000),
        transport: RustTransport.current(),
        mixinKey: '',
        wts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
      );

  /// 空间动态一页。过滤（屏蔽词 / 带货）与「整页被滤光就续取」在 Rust，
  /// 设置项同关注动态流。[offset] 首页传空串。
  static Future<LoadingState<feed_api.DynFeedData>> spaceDynamic({
    required int mid,
    required String offset,
    required String banWord,
    required bool antiGoods,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    final mixinKey = await _mixinKey();
    if (mixinKey == null) return const Error('WBI 签名密钥获取失败');
    try {
      final result = await read_api.spaceDynamic(
        context: await _readContext(Api.memberDynamic, mixinKey: mixinKey),
        mid: mid,
        offset: offset,
        banWord: banWord,
        antiGoods: antiGoods,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('空间动态', e, st);
    }
  }

  /// 空间动态搜索一页（不自动续取，同基线）。[offset] 首页传空串。
  static Future<LoadingState<feed_api.DynFeedData>> spaceDynamicSearch({
    required int mid,
    required int page,
    required String offset,
    required String keyword,
    required String banWord,
    required bool antiGoods,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await read_api.spaceDynamicSearch(
        context: await _readContext(Api.dynSearch),
        mid: mid,
        page: page,
        offset: offset,
        keyword: keyword,
        banWord: banWord,
        antiGoods: antiGoods,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('动态搜索', e, st);
    }
  }

  // ======================================== 转发列表、话题 feed、@ 搜索（#488）

  /// 动态转发列表一页（App gRPC）。[offset] 首页传 null，之后原样传回。
  static Future<LoadingState<list_api.RepostListPage>> repostList({
    required String dynamicId,
    String? offset,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await list_api.fetchRepostList(
        context: RustGrpc.context(),
        dynamicId: dynamicId,
        offset: offset,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('动态转发列表', e, st);
    }
  }

  /// 话题 feed 一页。到底判定与排序回落在 Rust（`bili_domain::dyn_list`）。
  /// [offset] 首屏传 null；刷新时基线传空串，照传。
  static Future<LoadingState<list_api.TopicFeedData>> topicFeed({
    required String topicId,
    required int sortBy,
    String? offset,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await list_api.topicFeed(
        context: await _readContext(Api.topicFeed),
        topicId: topicId,
        sortBy: sortBy,
        offset: offset,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('话题动态', e, st);
    }
  }

  /// 话题的折叠内容。
  static Future<LoadingState<list_api.TopicFeedData>> topicFold({
    required String topicId,
    required int sortBy,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await list_api.topicFold(
        context: await _readContext(Api.topicFold),
        topicId: topicId,
        sortBy: sortBy,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('话题折叠内容', e, st);
    }
  }

  /// @ 提及搜索（要登录）。[keyword] 为空时服务端返回默认分组。
  static Future<LoadingState<List<list_api.MentionGroup>>> mentionSearch({
    required String keyword,
  }) async {
    if (!RustCore.isReady) return const Error(_notReady);
    try {
      final result = await list_api.mentionSearch(
        context: await _readContext(Api.dynMention),
        keyword: keyword,
      );
      return _unwrap(result.data, result.errorDetail, result.errorCode);
    } catch (e, st) {
      return _crashed('@ 搜索', e, st);
    }
  }

  static const String _notReady = 'Rust Core 未就绪';

  static LoadingState<T> _unwrap<T>(T? data, String? detail, int? code) =>
      data == null ? Error(detail ?? '请求失败', code: code) : Success(data);

  /// 桥接层自身出错（未就绪、参数编码失败等）。不抛给 UI。
  static LoadingState<T> _crashed<T>(String what, Object e, StackTrace st) {
    if (kDebugMode) debugPrint('[rust] $what 出错: $e\n$st');
    return Error('$e');
  }
}
