//! 取流（#370）：bvid →（必要时取详情拿 cid）→ 取流 + 补档。
//!
//! 只是把 `bili_api` 的函数按顺序调起来；选流规则在 `bili_core::play_plan`，
//! 补档在 `bili_api::client::fetch_play_url_supplemented`。账号：本单只做
//! 未登录（AGENTS.md §3 的 `Accounts.video` 随模块 4 的登录接上）。

use bili_api::request::PlayUrlParams;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::play_failure::{self, PlayFailure};
use bili_domain::playurl::PlayUrl;
use bili_domain::sponsor_block::SkipSegment;
use bili_domain::video::VideoType;
use bili_protocol::risk::SystemEntropy;

use crate::session::{Session, api};

pub struct Fetched {
    pub title: String,
    /// 实际播的分 P（`cid <= 0` 时由详情补上）；弹幕按它取（#380）。
    pub cid: i64,
    pub play: PlayUrl,
    /// 取流槽位有没有登录（#882）：试看结束时据此引导登录还是提示大会员 /
    /// 购买。记的是**这次取流**用的账号，播放中途登录不改变这次的结论。
    pub play_logged_in: bool,
    /// 稿件详情的 `is_upower_exclusive`（#888，试看原因用）：详情页登记的，
    /// 或这里自己取详情时拿到的。
    pub upower_exclusive: Option<bool>,
    /// 取流带了番剧 / 影视分集 id（#867 / #888）：这条按番剧算，不是充电专属。
    pub pgc_episode: bool,
    /// 番剧官方片头片尾，不走第三方取片段。
    pub official_clips: Vec<SkipSegment>,
}

/// 详情页登记的取流线索（见 `player::note_detail`）。
#[derive(Clone, Copy, Default)]
pub struct Hint {
    /// 番剧 / 影视分集 id（#867）。
    pub ep_id: Option<i64>,
    /// 是否充电专属（#888）。
    pub upower_exclusive: Option<bool>,
    /// 番剧详情播放页（#903）登记的季 id：有它就直接按 PGC 取流（基线 PGC 页
    /// `videoType == pgc`），不先走 UGC 接口再被拒。
    pub season_id: Option<i64>,
    /// 课程（#919）那一讲的 aid：有它就按课程取流（`VideoType::Pugv`）。
    pub pugv_aid: Option<i64>,
}

/// 取流失败：`message` 是诊断用的原文（哪一步、哪个接口、业务码），进日志；
/// `failure` 是 Rust 规则给的分类（#867），宿主按它给可读提示。
pub struct FetchError {
    pub message: String,
    pub failure: PlayFailure,
}

impl FetchError {
    fn other(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            failure: PlayFailure::Other,
        }
    }
}

/// `cid <= 0` 表示没给分 P，取详情拿第一 P 的 cid（详情页汇合后由详情页给）。
/// `hint.ep_id`：详情的 `redirect_url` 指向番剧 / 影视某一集时那一集的 id（#867，
/// 见 `bili_domain::play_failure::redirect_ep_id`）；带上后 UGC 接口拒绝时
/// `fetch_play_url` 会改按 PGC 再取一次。
pub async fn fetch(
    session: &Session,
    bvid: &str,
    cid: i64,
    hint: Hint,
) -> Result<Fetched, FetchError> {
    let anon = session.get().await;
    let Some(key) = &anon.mixin_key else {
        return Err(FetchError::other("WBI 签名密钥获取失败"));
    };
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    // 详情归「记录观看」槽位、取流归「取流」槽位（AGENTS.md §3 点名的最容易
    // 丢的那条），各取各的账号（#408）。
    let ctx = session.context(&anon, api::VIDEO_VIEW);
    let play_ctx = session.context(&anon, api::PLAY_URL);
    let play_logged_in = session.account_for(api::PLAY_URL).is_some();
    let wts = chrono::Local::now().timestamp();
    // 失败要说清是哪一步、哪个接口：HTTP 非 2xx 的状态码在 `check_status` 的
    // 详情里（「HTTP 412：…」），接口业务码在信封错误里（「code -404: …」）。
    // 只有取流这一步按码分类（#867）；取详情失败照旧给诊断信息。
    let step = move |what: &'static str, path: &'static str, classify: bool| {
        move |e: bili_domain::error::DomainError| {
            crate::login::note_error_code(e.code());
            FetchError {
                message: format!("{what}（{path}）失败：{e}"),
                failure: if classify {
                    play_failure::classify(e.code(), play_logged_in)
                } else {
                    PlayFailure::Other
                },
            }
        }
    };

    let Hint {
        ep_id,
        upower_exclusive,
        season_id,
        pugv_aid,
    } = hint;
    // 番剧详情播放页（#903）：ep_id 与 season_id 都给了才直接按 PGC 取。
    let pgc_direct = season_id.is_some() && ep_id.is_some();
    let (cid, title, ep_id, upower_exclusive) = if cid > 0 {
        (cid, String::new(), ep_id, upower_exclusive)
    } else {
        let detail = bili_api::client::fetch_video_detail(&transport, &ctx, bvid, key, wts)
            .await
            .map_err(step(
                "取视频详情",
                bili_api::request::path::VIDEO_DETAIL,
                false,
            ))?;
        let cid = detail
            .cid
            .ok_or_else(|| FetchError::other("详情里没有 cid"))?;
        let ep_id = ep_id.or_else(|| play_failure::redirect_ep_id(detail.redirect_url.as_deref()));
        let upower_exclusive = upower_exclusive.or(detail.is_upower_exclusive);
        (
            cid,
            detail.title.unwrap_or_default(),
            ep_id,
            upower_exclusive,
        )
    };

    let params = PlayUrlParams {
        // 课程按 aid 取（基线 `viewPugv` 进页带的是 aid）。
        avid: pugv_aid.filter(|_| pgc_direct),
        bvid: Some(bvid.to_owned()),
        // 详情入口只拿到分集 id 时，UGC 接口拒绝后也会改按 PGC 取（#867）。
        ep_id,
        season_id: season_id.filter(|_| pgc_direct),
        cid,
        qn: bili_core::play_plan::REQUEST_QUALITY,
        video_type: if pgc_direct && pugv_aid.is_some() {
            VideoType::Pugv
        } else if pgc_direct {
            VideoType::Pgc
        } else {
            VideoType::Ugc
        },
        // 未登录一律试看 1080P。「登录」看的是取流账号
        // （`Accounts.get(AccountType.video).isLogin`）。
        try_look: bili_domain::download_task::play_try_look(play_logged_in),
        // 基线 `Pref.audioNormalization` 默认 '0'（关）。
        voice_balance: false,
        language: None,
        fallback: false,
    };
    let play = bili_api::client::fetch_play_url_supplemented(
        &transport,
        &play_ctx,
        &params,
        &mut SystemEntropy,
        key,
        wts,
    )
    .await
    .map_err(step(
        "取流",
        if pgc_direct {
            bili_api::request::path::PLAY_URL_OGV
        } else {
            bili_api::request::path::PLAY_URL_UGC
        },
        true,
    ))?;
    let official_clips = if ep_id.is_some() && pugv_aid.is_none() {
        bili_core::playback::pgc_clip_segments(
            play.clip_info_list.as_deref().unwrap_or_default(),
            play.time_length,
        )
    } else {
        Vec::new()
    };
    Ok(Fetched {
        title,
        cid,
        play,
        play_logged_in,
        upower_exclusive,
        pgc_episode: ep_id.is_some(),
        official_clips,
    })
}
