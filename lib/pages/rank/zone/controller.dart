import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/pages/common/common_controller.dart'
    show RefreshImplMixin;
import 'package:kilikili/pages/common/common_list_controller.dart';
import 'package:kilikili/services/rust/rust_video_feed.dart';
import 'package:kilikili/services/rust/rust_pgc.dart';
import 'package:kilikili/services/rust/rust_rank_zone.dart';

class ZoneController extends CommonListController with RefreshImplMixin {
  ZoneController(this.zone);

  final RankZoneInfo zone;

  /// GetX 的 tag。沿用原先 `RankType` 时代的拼法（`rid` 与 `seasonType`
  /// 恰有一个为空），两个分区不会撞。
  static String tagOf(RankZoneInfo zone) => '${zone.rid}${zone.seasonType}';

  @override
  void onInit() {
    super.onInit();
    queryData();
  }

  @override
  Future<LoadingState> customGetData() {
    if (zone.rid case final rid?) {
      return RustVideoFeed.rank(rid.toInt());
    }
    // 走哪条 PGC 排行榜接口、统计几天，都由分区表给出（bili_domain::rank_zone）。
    return RustPgc.rank(
      season: zone.pgcSeasonApi,
      day: zone.pgcDay.toInt(),
      seasonType: zone.seasonType!.toInt(),
    );
  }
}
