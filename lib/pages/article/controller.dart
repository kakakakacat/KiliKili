import 'dart:convert';

import 'package:kilikili/rust/api/article.dart' as article_api;
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/common/dynamic/article_type.dart';
import 'package:kilikili/models/common/image_preview_type.dart';
import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/models/model_avatar.dart';
import 'package:kilikili/models_new/dynamic/dyn_mention/item.dart';
import 'package:kilikili/pages/common/dyn/common_dyn_controller.dart';
import 'package:kilikili/pages/common/reply/reply_controller.dart';
import 'package:kilikili/services/rust/rust_video_write.dart';
import 'package:kilikili/services/rust/rust_dynamic.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/extension/get_ext.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:kilikili/utils/url_utils.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';

class ArticleController extends CommonDynController
    with
        GetSingleTickerProviderStateMixin,
        ReplyLocateMixin,
        MainReplyLocateMixin,
        DynReplyLocateMixin {
  late String id;
  late ArticleType type;

  late String url;
  late int commentId;
  @override
  int get oid => commentId;
  late int commentType;
  @override
  int get replyType => commentType;
  final summary = Summary();
  @override
  MentionItem? get mentionItem => summary.author?.mentionItem;

  late final RxInt topIndex = 0.obs;

  @override
  dynamic get sourceId => article_api.articleSourceId(
    commentType: commentType,
    commentId: commentId,
    id: id,
  );

  final RxBool isLoaded = false.obs;

  /// 图文详情（Rust，#487）：正文块、标题、评论区 id、头图。
  article_api.OpusDetailData? opusDetail;

  /// 作者 / 计数 / 部落 / 文集 / 屏蔽模块与转发面板还在吃 Dart 的
  /// `DynamicItemModel`，由 [opusDetail] 的 `rawJson` 过渡构造（随 #486 /
  /// #488 卡片模型迁完删）。标题信息从 summary 获取，动态没有 favorite。
  DynamicItemModel? opusData;

  /// 专栏详情（Rust，#487）：正文已统一成块（图文段落 / ops / HTML）。
  article_api.ArticleViewData? articleData;
  final stats = Rxn<ModuleStatModel>();

  /// 正文块；`null` 表示这篇没有正文（图文走屏蔽提示，专栏显示 NULL）。
  List<article_api.ArticleBlock>? get blocks =>
      opusDetail?.blocks ?? articleData?.blocks;

  List<SourceModel>? _images;
  List<SourceModel> images() => _images ??= [
    for (final url in opusDetail?.gallery ?? articleData?.gallery ?? const [])
      SourceModel(url: url),
  ];

  article_api.ArticleKind get _kind => type == .read
      ? article_api.ArticleKind.read
      : article_api.ArticleKind.opus;

  @override
  void onInit() {
    super.onInit();
    id = args['id']!;
    type = args['type']!;

    // to opus
    if (type == .read) {
      UrlUtils.parseRedirectUrl(
        article_api.articleReadProbeUrl(cvId: id),
      ).then((url) {
        if (url != null) {
          final opusId = article_api.articleRedirectOpusId(url: url);
          if (opusId != null) {
            id = opusId;
            type = .opus;
          }
          Get.putOrFind(() => this, tag: type.name + id);
        }
        init();
      });
    } else {
      init();
    }
  }

  void init() {
    url = article_api.articlePageUrl(kind: _kind, id: id);
    commentType = article_api.articleReplyType(kind: _kind);

    _queryContent();
  }

  Future<bool> queryOpus(String opusId) async {
    final res = await RustDynamic.opusDetail(opusId: opusId);
    if (res case Success(:final response)) {
      //fallback
      if (response.fallbackId case final fallbackId?) {
        id = fallbackId;
        type = .read;
        init();
        return false;
      }
      final item = DynamicItemModel.fromOpusJson(
        jsonDecode(response.rawJson) as Map<String, dynamic>,
      );
      opusDetail = response;
      opusData = item;
      commentType = response.commentType!;
      commentId = response.commentId!;
      if (showDynActionBar) {
        if (article_api.articleNeedsInfo(
          showActionBar: true,
          hasModuleStat: response.hasStat,
        )) {
          getArticleInfo();
        } else {
          stats.value = item.modules.moduleStat;
        }
      }
      summary
        ..author ??= item.modules.moduleAuthor
        ..title ??= response.title;
      return true;
    } else {
      loadingState.value = res as Error;
      return false;
    }
  }

  Future<bool> queryRead(int cvid) async {
    final res = await RustDynamic.articleView(cvId: cvid.toString());
    if (res case Success(:final response)) {
      articleData = response;
      summary
        ..author ??= response.authorMid == null && response.authorName == null
            ? null
            : Avatar.fromJson({
                'mid': response.authorMid,
                'name': response.authorName,
                'face': response.authorFace,
              })
        ..title ??= response.title
        ..cover ??= response.originImageUrls.firstOrNull;

      if (showDynActionBar) {
        getArticleInfo();
      }
      return true;
    } else {
      loadingState.value = res as Error;
      return false;
    }
  }

  // stats
  Future<bool> getArticleInfo([bool isGetCover = false]) async {
    final res = await RustDynamic.articleInfo(cvId: commentId.toString());
    if (res case Success(:final response)) {
      summary
        ..cover ??= response.originImageUrls.firstOrNull
        ..title ??= response.title;

      stats.value ??= ModuleStatModel(
        comment: DynamicStat(count: response.stats?.reply?.toInt()),
        forward: DynamicStat(count: response.stats?.share?.toInt()),
        like: DynamicStat(
          count: response.stats?.like?.toInt(),
          // 基线这里拿 like 的**计数**与 1 相比当作「已点赞」。看着像 bug，
          // 但它是上游的行为，这一批只迁解析、不改语义（#150）。
          status: response.stats?.like?.toInt() == 1,
        ),
        favorite: DynamicStat(
          count: response.stats?.favorite?.toInt(),
          status: response.favorite,
        ),
      );
      return true;
    }
    if (isGetCover) {
      res.toast();
    }
    return false;
  }

  // 请求动态内容
  Future<void> _queryContent() async {
    if (type != .read) {
      isLoaded.value = await queryOpus(id);
    } else {
      commentId = int.parse(id);
      isLoaded.value = await queryRead(commentId);
    }
    if (isLoaded.value) {
      queryData();
      if (article_api.articleShouldReportHistory(
        loaded: true,
        heartbeatLogin: Accounts.heartbeat.isLogin,
        historyPause: Pref.historyPause,
      )) {
        RustVideoWrite.historyReport(
          aid: commentId,
          type: article_api.articleHistoryType(),
        );
      }
    }
  }

  Future<void> onFav() async {
    final favorite = stats.value?.favorite;
    if (favorite == null) return;
    final isFav = favorite.status ?? false;
    // 走哪条写接口、传什么目标状态在 Rust（`bili_domain::article::fav_plan`）。
    final plan = article_api.articleFavPlan(kind: _kind, isFav: isFav);
    final res = plan.useArticleApi
        ? await RustFav.favArticleWrite(id: commentId, fav: plan.fav)
        : await RustFav.communityAction(
            opusId: id,
            action: plan.communityAction,
          );
    if (res.isSuccess) {
      favorite
        ..status = !isFav
        ..count = (favorite.count ?? 0) + (isFav ? -1 : 1);
      stats.refresh();
      SmartDialog.showToast('${isFav ? '取消' : ''}收藏成功');
    } else {
      res.toast();
    }
  }

  Future<void> onLike() async {
    final like = stats.value?.like;
    if (like == null) return;
    final isLike = like.status ?? false;
    final res = await RustDynamic.thumb(
      dynamicId: opusDetail?.idStr ?? articleData?.dynIdStr,
      up: article_api.articleLikeUp(isLike: isLike),
    );
    if (res.errorKind == null) {
      like
        ..status = !isLike
        ..count = (like.count ?? 0) + (isLike ? -1 : 1);
      stats.refresh();
      SmartDialog.showToast(!isLike ? '点赞成功' : '取消赞');
    } else {
      SmartDialog.showToast(res.errorDetail ?? '动态点赞失败');
    }
  }

  @override
  Future<void> onReload() {
    if (!isLoaded.value) {
      return Future.syncValue(null);
    }
    return super.onReload();
  }
}

class Summary {
  Avatar? author;
  String? title;
  String? cover;

  Summary({this.author, this.title, this.cover});
}
