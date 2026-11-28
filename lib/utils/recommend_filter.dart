import 'package:kilikili/utils/storage_pref.dart';

abstract final class RecommendFilter {
  static int minDurationForRcmd = Pref.minDurationForRcmd;
  static int minPlayForRcmd = Pref.minPlayForRcmd;
  static int minLikeRatioForRecommend = Pref.minLikeRatioForRecommend;
  static bool exemptFilterForFollowed = Pref.exemptFilterForFollowed;
  static bool applyFilterToRelatedVideos = Pref.applyFilterToRelatedVideos;
  static RegExp rcmdRegExp = RegExp(
    Pref.banWordForRecommend,
    caseSensitive: false,
  );
  static bool enableFilter = rcmdRegExp.pattern.isNotEmpty;

  /// 分区关键词过滤。原先是 `VideoHttp.zoneRegExp`——它与上面几条是同一
  /// 批设置，分散在两个类里，S3 迁移时要同时读两处才能把规则传给 Rust。
  static RegExp zoneRegExp = RegExp(Pref.banWordForZone, caseSensitive: false);
  static bool enableZoneFilter = zoneRegExp.pattern.isNotEmpty;

  // 判定规则本身（拉黑、屏蔽词、时长 / 播放 / 点赞率、已关注豁免）只在
  // Rust：`bili_domain::video_feed::FeedFilter` 与 `video_rcmd::RcmdItem::kept_by`。
  // 这里只保存设置的当前取值，随每次请求传过去。原先的 `filterWithExempt` /
  // `filterAll` 等随首页推荐迁移（#336）删除，它们最后的调用方就是推荐。
}
