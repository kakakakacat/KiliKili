import 'package:kilikili/models/model_rec_video_item.dart';
import 'package:kilikili/models/model_video.dart';
import 'package:kilikili/rust/api/video_rcmd.dart' as rust show RcmdReason;
import 'package:kilikili/rust/api/video_rcmd.dart' show RcmdVideoItem;

/// App 端推荐的一条。
///
/// 协议解析已在 Rust（#336，`bili_api::video_rcmd::parse_app`）：「竖屏」不算
/// 推荐理由、从理由里抠点赞数、「已关注 / 新关注」判成已关注，都在那边做完。
/// 这里只把 typed 结构搬进列表控件认的 UI 模型，留存理由见
/// [RcmdVideoItemModel]。
class RcmdVideoItemAppModel extends BaseRcmdVideoItemModel {
  int? get id => aid;
  String? talkBack;

  String? cardType;
  ThreePoint? threePoint;

  RcmdVideoItemAppModel.fromRust(RcmdVideoItem i) {
    aid = i.aid?.toInt();
    bvid = i.bvid;
    cid = i.cid?.toInt();
    cover = i.cover;
    stat = RcmdStat.empty()
      ..view = i.view?.toInt()
      ..like = i.like?.toInt()
      ..danmu = i.danmaku?.toInt();
    duration = i.duration.toInt();
    title = i.title ?? '';
    goto = i.goto;
    owner = RcmdOwner(mid: i.ownerMid?.toInt(), name: i.ownerName);
    rcmdReason = i.rcmdReason;
    isFollowed = i.isFollowed;
    param = i.param?.toInt();
    uri = i.uri;
    talkBack = i.talkBack;
    pgcBadge = i.pgcBadge;
    cardType = i.cardType;
    threePoint = i.dislikeReasons == null && i.feedbacks == null
        ? null
        : ThreePoint(
            dislikeReasons: i.dislikeReasons?.map(Reason.fromRust).toList(),
            feedbacks: i.feedbacks?.map(Reason.fromRust).toList(),
          );
    desc = i.desc;
  }
}

class RcmdStat extends BaseStat {
  RcmdStat.empty();
}

class RcmdOwner extends BaseOwner {
  RcmdOwner({int? mid, String? name}) {
    this.mid = mid;
    this.name = name;
  }
}

class ThreePoint {
  ThreePoint({this.dislikeReasons, this.feedbacks});

  List<Reason>? dislikeReasons;
  List<Reason>? feedbacks;
}

class Reason {
  int? id;
  String? name;
  String? toast;

  Reason.fromRust(rust.RcmdReason r)
    : id = r.id?.toInt(),
      name = r.name,
      toast = r.toast;
}
