import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/init.dart';
import 'package:kilikili/models_new/pagelist/page_item.dart';
import 'package:kilikili/utils/extension/iterable_ext.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';

/// 搜索结果、热搜与默认词已经迁到 Rust 的 typed 直连（S9 / issue #59）：
/// `searchByType`、`searchTrending`、`searchRecommend` 现在在
/// `lib/services/rust/rust_search.dart`。
///
/// 联想词也已迁走（#361，`RustSearch.suggest`）。本文件剩下的几个函数都
/// 不属于搜索域，刻意留在原地：
///
/// - `ab2c` / `ab2cWithDimension`：取分 P 列表，属视频页（S3 / #53）
/// - ~~`pgcInfo` / `pugvInfo`~~：番剧与课堂详情，已随 S10 第二批迁走，
///   见 `lib/services/rust/rust_pgc.dart`
/// - `topicPubSearch`：话题发布页的搜索，属动态（S5 / #55）
///
/// 它们住在 `search.dart` 里只是历史归档位置的问题。顺手一起迁会把三个
/// 切片的模型拖进搜索的 PR，与 ADR-011 决策六「不要为共享模型把别的切片
/// 拖进自己的 PR」是同一个理由。本文件在最后一个切片迁完后删除。
abstract final class SearchHttp {
  static Future<int?> ab2c({dynamic aid, dynamic bvid, int? part}) async {
    return (await ab2cWithDimension(aid: aid, bvid: bvid, part: part))?.cid;
  }

  static Future<PageItem?> ab2cWithDimension({
    dynamic aid,
    dynamic bvid,
    int? part,
  }) async {
    final res = await Request().get(
      Api.ab2c,
      queryParameters: {'aid': ?aid, 'bvid': ?bvid},
    );
    if (res.data['code'] == 0) {
      if (res.data['data'] case List list) {
        final target = part != null
            ? (list.getOrNull(part - 1) ?? list.firstOrNull)
            : list.firstOrNull;
        if (target != null) {
          return PageItem.fromJson(target);
        }
      }
      return null;
    } else {
      SmartDialog.showToast("ab2c error: ${res.data['message']}");
      return null;
    }
  }
}
