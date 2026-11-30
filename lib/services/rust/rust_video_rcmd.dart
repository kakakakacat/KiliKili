import 'package:kilikili/common/constants.dart';
import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/constants.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/account_type.dart';
import 'package:kilikili/models/common/rcmd_source.dart';
import 'package:kilikili/models/home/rcmd/result.dart';
import 'package:kilikili/models/model_rec_video_item.dart';
import 'package:kilikili/rust/api/video_rcmd.dart' as rust_api;
import 'package:kilikili/services/rust/rust_request.dart';
import 'package:kilikili/services/rust/rust_transport.dart';
import 'package:kilikili/services/rust/rust_video_feed.dart';
import 'package:kilikili/services/rust_core.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/recommend_filter.dart';
import 'package:kilikili/utils/wbi_sign.dart';
import 'package:flutter/foundation.dart';

/// 一次推荐取数的结果。
class RcmdPage {
  const RcmdPage({
    required this.items,
    required this.consumed,
    this.partialError,
  });

  final List<BaseRcmdVideoItemModel> items;

  /// 成功了几次请求。`fresh_idx` 加上它就是下一次的起点。
  final int consumed;

  /// 攒到一部分之后失败的原因；`items` 仍然有效。
  final String? partialError;
}

/// 首页推荐的取数路径（#336）：三种来源的请求、解析、过滤与「攒够一屏」
/// 都在 Rust（`bili_api::video_rcmd`）。基线 `VideoHttp.rcmdVideoList` /
/// `rcmdVideoListApp` 及其过滤函数已随本次迁移删除，没有降级开关
/// （ADR-011 决策四）。
abstract final class RustVideoRcmd {
  /// 与基线 `BaseOptions` 一致的超时（`lib/http/init.dart`）。
  static const int _timeoutMs = 10000;

  /// 取推荐。`minCount` 为 0 时只请求一次（加载更多），大于 0 时由 Rust
  /// 连续请求直到攒够。
  static Future<LoadingState<RcmdPage>> fetch({
    required RcmdSource source,
    required int freshIdx,
    required int minCount,
  }) async {
    if (!RustCore.isReady) return const Error('Rust Core 未就绪，推荐暂不可用');
    try {
      final isApp = source == RcmdSource.app;
      String mixinKey = '';
      if (!isApp) {
        final key = await WbiSign.getWbiKeys();
        if (key.isEmpty) return const Error('WBI 签名密钥获取失败');
        mixinKey = key;
      }
      // 推荐的两条接口都归 `AccountType.recommend`（`bili_domain::account` 的接口表）。
      final account = Accounts.get(AccountType.recommend);
      final result = await rust_api.fetchRcmdVideos(
        context: rust_api.RcmdContext(
          baseUrl: HttpString.apiBaseUrl,
          cookie: isApp
              ? null
              : await RustRequest.cookieFor(account, Api.recommendListWeb),
          headers: isApp ? const [] : RustRequest.headersFor(account),
          timeoutMs: BigInt.from(_timeoutMs),
          transport: RustTransport.current(),
          mixinKey: mixinKey,
          wts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
          filter: RustVideoFeed.filterSettings(),
          exemptFollowed: RecommendFilter.exemptFilterForFollowed,
          buvid: account.buvid,
          appkey: Constants.appKey,
          appsec: Constants.appSec,
          accessKey: isApp ? account.accessKey : null,
        ),
        source: switch (source) {
          RcmdSource.app => rust_api.RcmdSourceKind.app,
          RcmdSource.web => rust_api.RcmdSourceKind.web,
          RcmdSource.desktop => rust_api.RcmdSourceKind.desktop,
        },
        freshIdx: freshIdx,
        minCount: minCount,
      );
      final data = result.data;
      if (data == null) return Error(result.errorDetail ?? '请求失败');
      return Success(
        RcmdPage(
          items: data.items
              .map<BaseRcmdVideoItemModel>(
                isApp
                    ? RcmdVideoItemAppModel.fromRust
                    : RcmdVideoItemModel.fromRust,
              )
              .toList(),
          consumed: data.consumed.toInt(),
          partialError: data.partialError,
        ),
      );
    } catch (e, st) {
      if (kDebugMode) debugPrint('[rust] 取推荐出错: $e\n$st');
      return Error('$e');
    }
  }

  /// 「保留上次数据」时旧列表留几条。规则在 Rust（超过 200 条只留前 50）。
  static int keepLastCount(int previousLength) =>
      rust_api.rcmdKeepLastCount(previousLen: previousLength).toInt();
}
