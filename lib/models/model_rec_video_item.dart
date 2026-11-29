import 'package:kilikili/models/model_owner.dart';
import 'package:kilikili/models/model_video.dart';
import 'package:kilikili/rust/api/video_rcmd.dart' show RcmdVideoItem;

abstract class BaseRcmdVideoItemModel extends BaseVideoItemModel {
  String? goto;
  String? uri;
  String? rcmdReason;

  // app推荐专属
  int? param;
  String? pgcBadge;
}

/// Web 端 / 桌面端推荐的一条。
///
/// **这个类已经不解析协议**：#336 把推荐三种来源的请求、解析与过滤都搬到了
/// Rust（`bili_api::video_rcmd`），`fromJson` 随之删除，只剩 [fromRust]。
/// 它仍留在 Dart 的理由同 `HotVideoItemModel`：列表控件依赖
/// `BaseRcmdVideoItemModel` 这套 UI 模型（ADR-011 决策六）。
class RcmdVideoItemModel extends BaseRcmdVideoItemModel {
  RcmdVideoItemModel.fromRust(RcmdVideoItem i) {
    aid = i.aid?.toInt();
    bvid = i.bvid;
    cid = i.cid?.toInt();
    goto = i.goto;
    uri = i.uri;
    cover = i.cover;
    title = i.title ?? '';
    duration = i.duration.toInt();
    pubdate = i.pubdate?.toInt();
    owner = Owner(
      mid: i.ownerMid?.toInt(),
      name: i.ownerName,
      face: i.ownerFace,
    );
    stat = Stat.empty()
      ..view = i.view?.toInt()
      ..like = i.like?.toInt()
      ..danmu = i.danmaku?.toInt();
    isFollowed = i.isFollowed;
    rcmdReason = i.rcmdReason;
  }
}
