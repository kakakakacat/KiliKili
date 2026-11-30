import 'dart:async';
import 'dart:math' as math;

import 'package:kilikili/common/widgets/dialog/simple_dialog_option.dart';
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/http/search.dart';
import 'package:kilikili/http/video.dart';
import 'package:kilikili/models/common/pgc_episode_type.dart';
import 'package:kilikili/models/common/video/source_type.dart';
import 'package:kilikili/models/common/video/video_type.dart';
import 'package:kilikili/models_new/pgc/pgc_info_model/episode.dart';
import 'package:kilikili/models_new/pgc/pgc_info_model/stat.dart';
import 'package:kilikili/models_new/video/video_detail/episode.dart'
    hide EpisodeItem;
import 'package:kilikili/models_new/video/video_detail/stat_detail.dart';
import 'package:kilikili/pages/common/common_intro_controller.dart';
import 'package:kilikili/pages/dynamics_repost/view.dart';
import 'package:kilikili/pages/video/reply/controller.dart';
import 'package:kilikili/rust/api/share_link.dart';
import 'package:kilikili/plugin/pl_player/models/play_repeat.dart';
import 'package:kilikili/services/rust/pgc_detail_compat.dart';
import 'package:kilikili/services/rust/rust_pgc.dart';
import 'package:kilikili/services/rust/rust_video_write.dart';
import 'package:kilikili/services/service_locator.dart';
import 'package:kilikili/utils/android/android_helper.dart';
import 'package:kilikili/utils/bili_utils.dart';
import 'package:kilikili/utils/feed_back.dart';
import 'package:kilikili/utils/global_data.dart';
import 'package:kilikili/utils/id_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:kilikili/utils/share_utils.dart';
import 'package:kilikili/utils/utils.dart';
import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

typedef OnChangePgcEpisode = Function(
  BaseEpisodeItem episode, {
  PgcEpisodeType? episodeType,
});

class PgcIntroController extends CommonIntroController {
  late int seasonId;
  late int epId;

  late final String pgcType = pgcItem.kind == 1 || pgcItem.kind == 4
      ? '追番'
      : '追剧';

  late final bool isPgc;

  /// 服务端那一刻说了什么。不可变。
  late PgcSeasonDetail pgcItem;

  /// 剧集面板按共享基类 `BaseEpisodeItem` 做多态消费，所以这里缓存一份
  /// 适配过的 Dart 剧集（见 `pgc_detail_compat.dart`）。**取数时转一次**，
  /// 不在 getter 里转——`episodes` 在翻页与定位里会被反复读。
  late List<EpisodeItem> _episodes;
  late List<List<EpisodeItem>> _sectionEpisodes;

  /// 点完赞/收藏之后会被就地改，所以是可变的 Dart 对象而不是 FRB 结构。
  PgcStat? _stat;

  /// 点赞/收藏之后会被就地改，界面读的是这一份。
  PgcStat? get stat => _stat;

  /// 正片（已适配成共享基类的子类）。
  List<EpisodeItem> get mainEpisodes => _episodes;

  /// 花絮各组（同上）。下标与 `pgcItem.sections` 一一对应。
  List<List<EpisodeItem>> get sectionEpisodes => _sectionEpisodes;

  void _applyDetail(PgcSeasonDetail detail) {
    pgcItem = detail;
    _episodes = detail.episodes.map(toDartEpisode).toList();
    _sectionEpisodes = detail.sections
        .map((s) => s.episodes.map(toDartEpisode).toList())
        .toList();
    _stat = toDartStat(detail.stat);
  }

  late PgcEpisodeType episodeType;

  ScrollController? seasonController;

  @override
  (Object, int) get getFavRidType => (epId, 24);

  @override
  StatDetail? getStat() => _stat;

  late final RxBool isFollowed = false.obs;
  late final RxInt followStatus = (-1).obs;
  late final RxBool isFav = (pgcItem.userStatus?.favored == 1).obs;

  late int seasonIndex = 0;
  late int episodeIndex = 0;
  late int sectionIndex = 0;
  late int pvIndex = 0;

  late final _replyCtr = Get.find<VideoReplyController>(tag: heroTag);

  @override
  void onInit() {
    final args = Get.arguments;
    seasonId = args['seasonId'];
    epId = args['epId'];
    isPgc = args['videoType'] == VideoType.pgc;
    _applyDetail(args['pgcItem']);
    if (args['sectionIndex'] case final int value) {
      episodeType = .section;
      sectionIndex = value;
    } else {
      episodeType = .episode;
    }

    super.onInit();

    // 基线是 `seasons?.indexWhere(...) ?? 0`：列表为 null 时取 0，找不到
    // 时取 -1。FRB 侧没有 null 列表，空列表等价于基线的 null 分支。
    seasonIndex = pgcItem.seasons.isEmpty
        ? 0
        : pgcItem.seasons.indexWhere((e) => e.seasonId == seasonId);
    _updateEpisodeIndex(cid.value);

    _onGetPgcInfo();
  }

  void _onGetPgcInfo() {
    if (isPgc) {
      if (isLogin) {
        queryIsFollowed();
        queryPgcLikeCoinFav();
      }
      queryVideoTags();
    }
  }

  // 获取点赞/投币/收藏状态
  Future<void> queryPgcLikeCoinFav() async {
    final result = await VideoHttp.pgcLikeCoinFav(epId: epId);
    if (result case Success(:final response)) {
      final hasLike = response.like == 1;
      final hasFav = response.favorite == 1;
      late final stat = _stat;
      if (hasLike) {
        stat?.like = math.max(1, stat.like);
      }
      if (hasFav) {
        stat?.favorite = math.max(1, stat.favorite);
      }
      this.hasLike.value = hasLike;
      coinNum.value = response.coinNumber!;
      this.hasFav.value = hasFav;
    } else {
      result.toast();
    }
  }

  // （取消）点赞
  @override
  Future<void> actionLikeVideo() async {
    if (!isLogin) {
      SmartDialog.showToast('账号未登录');
      return;
    }
    final newVal = !hasLike.value;
    final result = await RustVideoWrite.likeVideo(bvid: bvid, like: newVal);
    if (result case Success(:final response)) {
      SmartDialog.showToast(newVal ? response : '取消赞');
      _stat?.like += newVal ? 1 : -1;
      hasLike.value = newVal;
    } else {
      result.toast();
    }
  }

  @override
  int get copyright => 1;

  // 分享视频
  @override
  void actionShareVideo(BuildContext context) {
    // 链接怎么拼在 Rust（bili_core::share_link，#389）。
    final videoUrl = pgcShareUrl(
      epId: epId,
      playedMs: videoDetailCtr.playedTime?.inMilliseconds,
    );
    showDialog(
      context: context,
      builder: (_) => SimpleDialog(
        clipBehavior: Clip.hardEdge,
        contentPadding: const EdgeInsets.symmetric(vertical: 12),
        children: [
          DialogOption(
            child: const Text('复制链接', style: TextStyle(fontSize: 14)),
            onPressed: () {
              Get.back();
              Utils.copyText(videoUrl);
            },
          ),
          DialogOption(
            child: const Text('其它app打开', style: TextStyle(fontSize: 14)),
            onPressed: () {
              Get.back();
              PiliAndroidHelper.openUrl(videoUrl);
            },
          ),
          if (PlatformUtils.isMobile)
            DialogOption(
              child: const Text('分享视频', style: TextStyle(fontSize: 14)),
              onPressed: () {
                final item = findEpisode(cid.value);
                Get.back();
                ShareUtils.shareText(
                  '${pgcItem.title} ${item.showTitle}'
                  ' - $videoUrl',
                );
              },
            ),
          if (isLogin)
            DialogOption(
              child: const Text('分享至动态', style: TextStyle(fontSize: 14)),
              onPressed: () {
                Get.back();
                final item = findEpisode(cid.value);
                showModalBottomSheet(
                  context: context,
                  isScrollControlled: true,
                  useSafeArea: true,
                  builder: (context) => RepostPanel(
                    rid: epId,
                    /*
                    1：番剧 // 4097
                    2：电影 // 4098
                    3：纪录片 // 4101
                    4：国创 // 4100
                    5：电视剧 // 4099
                    6：漫画
                    7：综艺 // 4099
                  */
                    dynType: switch (pgcItem.kind) {
                      1 => 4097,
                      2 => 4098,
                      3 => 4101,
                      4 => 4100,
                      5 || 7 => 4099,
                      _ => -1,
                    },
                    pic: pgcItem.cover,
                    title: '${pgcItem.title}\n${item.showTitle}',
                    uname: '',
                    replyInfo: (
                      oid: videoDetailCtr.aid,
                      replyType: videoDetailCtr.videoType.replyType,
                    ),
                  ),
                );
              },
            ),
          if (isLogin)
            DialogOption(
              child: const Text(
                '分享至消息',
                style: TextStyle(fontSize: 14),
              ),
              onPressed: () {
                Get.back();
                try {
                  final item = findEpisode(cid.value);
                  final title =
                      item.shareCopy ??
                      '${pgcItem.title} ${item.showTitle ?? item.longTitle}';
                  PageUtils.pmShare(
                    context,
                    content: {
                      "id": epId.toString(),
                      "title": title,
                      "url": item.shareUrl,
                      "headline": title,
                      "source": 16,
                      "thumb": item.cover,
                      "source_desc": BiliUtils.pgcType2Label(pgcItem.kind),
                    },
                  );
                } catch (e) {
                  SmartDialog.showToast(e.toString());
                }
              },
            ),
        ],
      ),
    );
  }

  void _updateEpisodeIndex(int cid) {
    final index = math.max(0, episodes.indexWhere((e) => e.cid == cid));
    if (episodeType == .episode) {
      episodeIndex = index;
      pvIndex = -1;
    } else {
      episodeIndex = -1;
      pvIndex = index;
    }
  }

  // 修改分P或番剧分集
  @override
  Future<bool> onChangeEpisode(
    BaseEpisodeItem episode, {
    PgcEpisodeType? episodeType,
  }) async {
    try {
      if (episodeType != null) {
        this.episodeType = episodeType;
      }
      final int epId = episode.epId ?? episode.id!;
      final String bvid = episode.bvid ?? this.bvid;
      final int aid = episode.aid ?? IdUtils.bv2av(bvid);
      final int? cid =
          episode.cid ?? await SearchHttp.ab2c(aid: aid, bvid: bvid);
      if (cid == null) {
        return false;
      }
      final String? cover = episode.cover;

      // 重新获取视频资源
      this.epId = epId;

      _updateEpisodeIndex(cid);

      videoDetailCtr
        ..plPlayerController.pause()
        ..makeHeartBeat()
        ..onReset()
        ..epId = epId
        ..bvid = bvid
        ..aid = aid
        ..cid.value = cid
        ..queryVideoUrl();
      if (cover != null && cover.isNotEmpty) {
        videoDetailCtr.cover.value = cover;
      }

      // 重新请求评论
      if (videoDetailCtr.showReply) {
        try {
          if (_replyCtr.loadingState.value is! Loading) {
            _replyCtr.onReload();
          }
        } catch (_) {}
      }

      if (isPgc && isLogin) {
        queryPgcLikeCoinFav();
      }

      hasLater.value = videoDetailCtr.sourceType == SourceType.watchLater;
      queryOnlineTotal();
      queryVideoIntro(episode as EpisodeItem);
      return true;
    } catch (e) {
      if (kDebugMode) rethrow;
      return false;
    }
  }

  // 追番
  Future<void> pgcAdd() async {
    final result = await RustVideoWrite.pgcAdd(seasonId: pgcItem.seasonId);
    if (result case Success(:final response)) {
      isFollowed.value = true;
      followStatus.value = 2;
      SmartDialog.showToast(response);
    } else {
      result.toast();
    }
  }

  // 取消追番
  Future<void> pgcDel() async {
    final result = await RustVideoWrite.pgcDel(seasonId: pgcItem.seasonId);
    if (result case Success(:final response)) {
      isFollowed.value = false;
      SmartDialog.showToast(response);
    } else {
      result.toast();
    }
  }

  Future<void> pgcUpdate(int status) async {
    final result = await RustVideoWrite.pgcUpdate(
      seasonIds: pgcItem.seasonId.toString(),
      status: status,
    );
    if (result case Success(:final response)) {
      followStatus.value = status;
      SmartDialog.showToast(response);
    } else {
      result.toast();
    }
  }

  @override
  bool prevPlay() {
    final episodes = this.episodes;
    int currentIndex = episodes.indexWhere(
      (e) => e.cid == videoDetailCtr.cid.value,
    );
    int prevIndex = currentIndex - 1;
    PlayRepeat playRepeat = videoDetailCtr.plPlayerController.playRepeat;
    if (prevIndex < 0) {
      if (playRepeat == PlayRepeat.listCycle) {
        prevIndex = episodes.length - 1;
      } else {
        return false;
      }
    }
    onChangeEpisode(episodes[prevIndex]);
    return true;
  }

  /// 列表循环或者顺序播放时，自动播放下一个；自动连播时，播放相关视频
  @override
  bool nextPlay() {
    try {
      final episodes = this.episodes;

      PlayRepeat playRepeat = videoDetailCtr.plPlayerController.playRepeat;

      int currentIndex = episodes.indexWhere(
        (e) => e.cid == videoDetailCtr.cid.value,
      );
      int nextIndex = currentIndex + 1;
      // 列表循环
      if (nextIndex >= episodes.length) {
        if (playRepeat == PlayRepeat.listCycle) {
          nextIndex = 0;
        } else {
          return false;
        }
      }
      onChangeEpisode(episodes[nextIndex]);
      return true;
    } catch (_) {
      return false;
    }
  }

  // 一键三连
  @override
  Future<void> actionTriple() async {
    feedBack();
    if (!isLogin) {
      SmartDialog.showToast('账号未登录');
      return;
    }
    if (hasLike.value && hasCoin && hasFav.value) {
      // 已点赞、投币、收藏
      SmartDialog.showToast('已三连');
      return;
    }
    final result = await RustVideoWrite.pgcTriple(
      epId: epId,
      seasonId: seasonId,
    );
    if (result case Success(:final response)) {
      late final stat = _stat;
      if (response.like == 1 && !hasLike.value) {
        stat?.like++;
        hasLike.value = true;
      }
      if (response.coin == 1 && !hasCoin) {
        stat?.coin += 2;
        coinNum.value = 2;
        GlobalData().afterCoin(2);
      }
      if (response.favorite == 1 && !hasFav.value) {
        stat?.favorite++;
        hasFav.value = true;
      }
      if (!hasCoin) {
        SmartDialog.showToast('投币失败');
      } else {
        SmartDialog.showToast('三连成功');
      }
    } else {
      result.toast();
    }
  }

  Future<void> queryIsFollowed() async {
    // try {
    //   final result = await Request().get(
    //     'https://www.bilibili.com/bangumi/play/ss$seasonId',
    //   );
    //   dom.Document document = html_parser.parse(result.data);
    //   dom.Element? scriptElement =
    //       document.querySelector('script#__NEXT_DATA__');
    //   if (scriptElement != null) {
    //     dynamic scriptContent = jsonDecode(scriptElement.text);
    //     isFollowed.value =
    //         scriptContent['props']['pageProps']['followState']['isFollowed'];
    //     followStatus.value =
    //         scriptContent['props']['pageProps']['followState']['followStatus'];
    //   }
    // } catch (_) {}

    // ViewGrpc.view(bvid: bvid).then((res) {
    //   if (res.isSuccess) {
    //     ViewPgcAny view = ViewPgcAny.fromBuffer(res.data.supplement.value);
    //     final userStatus = view.ogvData.userStatus;
    //     isFollowed.value = userStatus.follow == 1;
    //     followStatus.value = userStatus.followStatus;
    //   }
    // });

    final res = await RustPgc.seasonStatus(seasonId);
    if (res case Success(:final response)) {
      isFollowed.value = response.follow == 1;
      // 基线这里是 `response['follow_status']`，Map 取值给的是 dynamic，
      // 接口缺这个字段时会把 null 塞进 RxInt。typed 之后它是可空的，
      // 缺失落回初始值 -1（「未知」），与 followStatus 的声明一致。
      followStatus.value = response.followStatus ?? -1;
    }
  }

  List<EpisodeItem> get episodes =>
      episodeType == .section ? _sectionEpisodes[sectionIndex] : _episodes;

  EpisodeItem findEpisode(int cid) {
    return episodes.firstWhere((e) => e.cid == cid);
  }

  @override
  void queryVideoIntro([EpisodeItem? episode]) {
    episode ??= findEpisode(cid.value);
    videoDetail
      ..value.title = episode.showTitle
      ..refresh();
    videoPlayerServiceHandler?.onVideoDetailChange(
      episode,
      cid.value,
      heroTag,
      artist: pgcItem.title,
    );
  }

  Future<void> onFavPugv(bool isFav) async {
    // isFav 是**当前**状态，目标是它的反面。
    final res = await RustFav.favPugvWrite(seasonId: seasonId, fav: !isFav);
    if (res.isSuccess) {
      this.isFav.toggle();
      SmartDialog.showToast('${isFav ? '取消' : ''}收藏成功');
    } else {
      res.toast();
    }
  }

  bool _changingSeason = false;
  bool get changingSeason => _changingSeason;

  Future<bool> changeSeason(int seasonId, int seasonIndex) async {
    if (_changingSeason) return false;
    _changingSeason = true;
    SmartDialog.showLoading();
    try {
      final res = await RustPgc.seasonDetail(
        pugv: !isPgc,
        seasonId: seasonId,
        epId: epId,
      );
      if (res case Success(:final response)) {
        final (PgcEpisode? episode, int? sectionIndex) = response.findEpisode();
        if (episode != null) {
          _applyDetail(response);
          this.seasonId = seasonId;
          this.seasonIndex = seasonIndex;
          this.sectionIndex = sectionIndex ?? 0;
          onChangeEpisode(
            toDartEpisode(episode),
            episodeType: sectionIndex != null ? .section : .episode,
          );
          _onGetPgcInfo();
          return true;
        } else {
          SmartDialog.showToast('剧集为空');
        }
      } else {
        res.toast();
      }
    } catch (_) {
    } finally {
      SmartDialog.dismiss();
      _changingSeason = false;
    }
    return false;
  }

  @override
  void onClose() {
    seasonController?.dispose();
    seasonController = null;
    super.onClose();
  }
}
