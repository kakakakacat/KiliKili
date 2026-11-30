import 'dart:convert';

import 'package:kilikili/http/api.dart';
import 'package:kilikili/http/init.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/pgc_lcf.dart';
import 'package:kilikili/models_new/video/video_detail/data.dart';
import 'package:kilikili/models_new/video/video_relation/data.dart';
import 'package:kilikili/services/rust/rust_flags.dart';
import 'package:kilikili/services/rust/rust_subtitle.dart';
import 'package:kilikili/services/rust/rust_video_detail.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/extension/string_ext.dart';
import 'package:kilikili/utils/id_utils.dart';
import 'package:kilikili/utils/storage.dart';
import 'package:kilikili/utils/subtitle_utils.dart';
import 'package:kilikili/services/rust/rust_reply_grpc.dart';
import 'package:kilikili/utils/utils.dart';
import 'package:kilikili/utils/wbi_sign.dart';
import 'package:dio/dio.dart';
import 'package:flutter/foundation.dart' show compute;

/// view层根据 status 判断渲染逻辑
abstract final class VideoHttp {
  // 首页推荐（Web / 桌面 / App 三种来源）已整条迁到 Rust（#336）：
  // `lib/services/rust/rust_video_rcmd.dart` 的 `RustVideoRcmd.fetch`。
  // 基线的 `rcmdVideoList`、`rcmdVideoListApp` 与 `_filterWebRcmd` /
  // `_filterAppRcmd` 一并删除。

  // 取流已整条迁到 Rust（issue #79 / ADR-011 决策四）：
  // `lib/services/rust/rust_play_url.dart` 的 `RustPlayUrl.fetch`。
  // 基线的 `videoUrl` 连同三条重试分支、shadow 比对与 `_parseVideoErr`
  // 一并删除——重试分支现在只在 `bili_api::client::fetch_play_url` 里有
  // 一份，错误文案搬到了 `playUrlErrorMessage`。

  // 视频信息 标题、简介
  static Future<LoadingState<VideoDetailData>> videoIntro({
    required String bvid,
  }) async {
    // 功能开关打开且取数成功时走 Rust；返回 null 即降级回下面的 Dart 路径
    // （RFC-0001 §5.3）。开关默认关闭。
    final viaRust = await RustVideoDetail.fetch(bvid);
    if (viaRust != null) return viaRust;

    final res = await Request().get(
      Api.videoIntro,
      queryParameters: await WbiSign.makSign({'bvid': bvid}),
    );
    if (res.data['code'] == 0) {
      return Success(VideoDetailData.fromJson(res.data['data']));
    } else {
      return Error(res.data['message']);
    }
  }

  static Future<LoadingState<VideoRelation>> videoRelation({
    required String bvid,
  }) async {
    final res = await Request().get(
      Api.videoRelation,
      queryParameters: {'aid': IdUtils.bv2av(bvid), 'bvid': bvid},
    );
    if (res.data['code'] == 0) {
      return Success(VideoRelation.fromJson(res.data['data']));
    } else {
      return Error(res.data['message']);
    }
  }

  // 相关视频
  // 获取点赞/投币/收藏状态 pgc
  static Future<LoadingState<PgcLCF>> pgcLikeCoinFav({
    required Object epId,
  }) async {
    final res = await Request().get(
      Api.pgcLikeCoinFav,
      queryParameters: {'ep_id': epId},
    );
    if (res.data['code'] == 0) {
      return Success(PgcLCF.fromJson(res.data['data']));
    } else {
      return Error(res.data['message']);
    }
  }

  // 发表评论 replyAdd

  // type	num	评论区类型代码	必要	类型代码见表
  // oid	num	目标评论区id	必要
  // root	num	根评论rpid	非必要	二级评论以上使用
  // parent	num	父评论rpid	非必要	二级评论同根评论id 大于二级评论为要回复的评论id
  // message	str	发送评论内容	必要	最大1000字符
  // plat	num	发送平台标识	非必要	1：web端 2：安卓客户端  3：ios客户端  4：wp客户端
  static Future<LoadingState<ReplyEntity?>> replyAdd({
    required int type,
    required int oid,
    required String message,
    int? root,
    int? parent,
    List? pictures,
    bool syncToDynamic = false,
    Map<String, int>? atNameToMid,
  }) async {
    final data = {
      'type': type,
      'oid': oid,
      if (root != null && root != 0) 'root': root,
      if (parent != null && parent != 0) 'parent': parent,
      'message': message,
      if (atNameToMid?.isNotEmpty == true)
        'at_name_to_mid': jsonEncode(atNameToMid), // {"name":uid}
      if (pictures != null) 'pictures': jsonEncode(pictures),
      if (syncToDynamic) 'sync_to_dynamic': 1,
      'csrf': Accounts.main.csrf,
    };
    final res = await Request().post(
      Api.replyAdd,
      data: data,
      options: Options(contentType: Headers.formUrlEncodedContentType),
    );
    if (res.data['code'] == 0) {
      try {
        // 字段改名（`uname`/`avatar`/`level_info`…）在 Rust
        // （`bili_api::reply_grpc_store::from_rest_reply`）。请求本身还在
        // 这里：写操作按 ADR-013 单独迁。
        final replyInfo = RustReplyGrpc.fromRestJson(
          jsonEncode(res.data['data']['reply']),
        );
        if (replyInfo == null) return const Success(null);
        if (RustReplyGrpc.encodeStored(replyInfo) case final bytes?) {
          GStorage.reply?.put(replyInfo.id.toString(), bytes);
        }
        return Success(replyInfo);
      } catch (e, s) {
        Utils.reportError(e, s);
        return const Success(null);
      }
    } else {
      return Error(res.data['message']);
    }
  }

  // 查看视频同时在看人数
  static Future<String?> getSubtitles(
    String subtitleUrl, {
    SubtitleFormat format = .vtt,
  }) async {
    if (RustFlags.rustSubtitleConvert) {
      // 按**纯文本**取回：这条路径的意义就在于 Dart 不解这份 JSON。
      final res = await Request().get(
        subtitleUrl.http2https,
        options: Options(responseType: ResponseType.plain),
      );
      // 不是字符串说明请求失败（Request.get 的异常分支返回一个 Map），
      // 与基线拿不到 body 时一样返回 null。
      if (res.data case final String body) {
        if (await RustSubtitle.convert(body, format) case final result?) {
          // text 为 null 表示响应里没有 body，基线此时也返回 null。
          return result.text;
        }
        // Rust 失败：用同一份正文走基线，不重新请求。
        return _subtitlesWithDart(jsonDecode(body), format);
      }
      return null;
    }

    final res = await Request().get(subtitleUrl.http2https);
    return _subtitlesWithDart(res.data, format);
  }

  /// 基线的字幕转换。[data] 是已解出的 JSON（Dio 解的，或降级时自己解的）。
  static Future<String?> _subtitlesWithDart(
    dynamic data,
    SubtitleFormat format,
  ) async {
    if (data?['body'] case List list) {
      switch (format) {
        case .json:
          throw UnimplementedError();
        case .vtt:
          return compute<List, String>(SubtitleUtils.json2Vtt, list);
        case .srt:
          return compute<List, String>(SubtitleUtils.json2Srt, list);
      }
    }
    return null;
  }

  // pgc 的两种排行榜已迁到 Rust（S10 第一批 / issue #60）：
  // `lib/services/rust/rust_pgc.dart` 的 `RustPgc.rank`。
  // 它们原本住在本文件只是归档位置的问题，模型（PgcRankItem）属 PGC 域。

  // 投屏取流（TV 接口）已迁到 Rust（#390）：
  // `lib/services/rust/rust_cast.dart` 的 `RustCast.tvPlayUrl`。
}
