import 'package:kilikili/rust/api/search_filter.dart' as rust_api;
import 'package:kilikili/services/rust_core.dart';

export 'package:kilikili/rust/api/search_filter.dart'
    show
        SearchArticleZoneOption,
        SearchDurationOption,
        SearchFilterTables,
        SearchOrderOption,
        SearchPubTimeOption,
        SearchUserOrderOption,
        SearchUserTypeOption,
        SearchVideoZoneOption;

/// 搜索结果的筛选项（#363）。表与发布时间区间的计算都在
/// `bili_domain::search_filter`，取代原先 `lib/models/common/search/` 下的
/// 三份枚举与 `SearchVideoController` 里的日期换算。
///
/// 每张表的第一行是默认选中项。选中行的字段原样塞进搜索请求即可。
abstract final class RustSearchFilter {
  /// Rust Core 未就绪时各表为空——那时搜索请求本来也发不出去
  /// （`RustSearch` 统一返回失败），与其给出一排点了必错的选项，不如空着。
  static final rust_api.SearchFilterTables tables = RustCore.isReady
      ? rust_api.searchFilterTables()
      : const rust_api.SearchFilterTables(
          videoOrders: [],
          videoDurations: [],
          videoZones: [],
          videoPubTimes: [],
          userOrders: [],
          userTypes: [],
          articleOrders: [],
          articleZones: [],
        );

  static int _nowSecs() => DateTime.now().millisecondsSinceEpoch ~/ 1000;

  /// 时区偏移每次现取：跨夏令时或用户改了系统时区，下一次筛选就跟上。
  static int _offset() => DateTime.now().timeZoneOffset.inSeconds;

  static int _secs(DateTime d) => d.millisecondsSinceEpoch ~/ 1000;

  static DateTime _date(int secs) =>
      DateTime.fromMillisecondsSinceEpoch(secs * 1000);

  /// 预设档位（最近一天 / 一周 / 半年）的区间，Unix 秒。
  static ({int begin, int end}) presetRange(int daysBack) {
    final r = rust_api.searchPubTimePresetRange(
      daysBack: daysBack,
      now: _nowSecs(),
      utcOffsetSecs: _offset(),
    );
    return (begin: r.begin, end: r.end);
  }

  /// 自定义区间：`begin` 当天 0 点到 `end` 当天 23:59:59，Unix 秒。
  static ({int begin, int end}) customRange(DateTime begin, DateTime end) {
    final r = rust_api.searchPubTimeCustomRange(
      begin: _secs(begin),
      end: _secs(end),
      utcOffsetSecs: _offset(),
    );
    return (begin: r.begin, end: r.end);
  }

  /// 两个日期选择器的初值（本月 1 日 0 点、今天 23:59:59）。
  static ({DateTime begin, DateTime end}) customDefault() {
    if (!RustCore.isReady) {
      final now = DateTime.now();
      return (begin: now, end: now);
    }
    final r = rust_api.searchPubTimeCustomDefault(
      now: _nowSecs(),
      utcOffsetSecs: _offset(),
    );
    return (begin: _date(r.begin), end: _date(r.end));
  }

  /// 起始日期选择器最早能选到的那天。Rust Core 未就绪时给纪元起点，只为
  /// 不让日期选择器的断言（`firstDate <= initialDate`）炸掉；那时搜索本身
  /// 已不可用，刻意不在 Dart 再抄一份 2009-06-26。
  static DateTime dateMin() => RustCore.isReady
      ? _date(rust_api.searchPubDateMin(utcOffsetSecs: _offset()))
      : DateTime.fromMillisecondsSinceEpoch(0);
}
