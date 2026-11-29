import 'package:kilikili/rust/api/rank_zone.dart' as rust_api;
import 'package:kilikili/services/rust_core.dart';

export 'package:kilikili/rust/api/rank_zone.dart' show RankZoneInfo;

/// 首页「分区」标签的分区表（#340）。表在 `bili_domain::rank_zone`，
/// 取代原先的 `RankType` 枚举。
abstract final class RustRankZone {
  /// 分区表，顺序即界面上的顺序。Rust Core 未就绪时为空——那时分区页的
  /// 每个请求本来也发不出去，与其给出一排点了必错的标签，不如直接空着。
  static final List<rust_api.RankZoneInfo> all = RustCore.isReady
      ? List.unmodifiable(rust_api.rankZones())
      : const [];
}
