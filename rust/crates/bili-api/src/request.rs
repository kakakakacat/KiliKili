//! 请求构造：路径 + 已签名的查询参数。
//!
//! 产出是一个**纯数据**的 [`PreparedRequest`]，由调用方经
//! [`crate::http::HttpTransport`] 去发（Stage 1 是基线的 Dio）。这样请求
//! 的形状可以被 fixture 锁死，而不需要起网络或 mock 一整个 HTTP 客户端。

use bili_domain::video::VideoType;

use crate::http::Idempotency;
use bili_protocol::risk::{self, RiskTokens};
use bili_protocol::wbi;

/// 接口路径常量。与基线 `v0.1.0:lib/http/api.dart` 保持一致。
pub mod path {
    /// 视频详情（WBI 签名版）。
    pub const VIDEO_DETAIL: &str = "/x/web-interface/wbi/view";
    /// 取流：UGC。
    pub const PLAY_URL_UGC: &str = "/x/player/wbi/playurl";
    /// 取流：PGC/PUGV 主接口。
    pub const PLAY_URL_OGV: &str = "/ogv/player/playview";
    /// 取流：PGC 降级接口。
    pub const PLAY_URL_PGC: &str = "/pgc/player/web/v2/playurl";
    /// 取流：PUGV 降级接口。
    pub const PLAY_URL_PUGV: &str = "/pugv/player/web/playurl";
    /// 导航信息。WBI 的 `img_key`/`sub_key` 由此而来。
    pub const NAV: &str = "/x/web-interface/nav";
}

/// 待发送的请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRequest {
    pub path: &'static str,
    /// 查询参数，**已按 key 升序**且含 `wts`/`w_rid`。
    ///
    /// 用有序列表而非 Map：签名覆盖的是序列化后的字符串，顺序是签名
    /// 的一部分，换成 Map 等于把这个约束交给调用方的实现细节。
    pub query: Vec<(String, String)>,
}

/// 构造视频详情请求。
///
/// `mixin_key` 由 [`bili_protocol::wbi::mixin_key`] 从 nav 接口的
/// key 推导；`wts` 由调用方注入（Unix 秒），使本函数保持纯函数，可被
/// golden fixture 固定。
///
/// 返回 `None` 表示 `bvid` 为空——没有 bvid 的详情请求必然失败，与其
/// 发出去换一个业务错误码，不如在此处就拒绝。
#[must_use]
pub fn video_detail(bvid: &str, mixin_key: &str, wts: i64) -> Option<PreparedRequest> {
    if bvid.is_empty() {
        return None;
    }

    let mut query = vec![
        ("bvid".to_owned(), bvid.to_owned()),
        ("wts".to_owned(), wts.to_string()),
    ];
    query.sort_by(|a, b| a.0.cmp(&b.0));

    let w_rid = wbi::sign(&query, mixin_key);
    query.push(("w_rid".to_owned(), w_rid));

    Some(PreparedRequest {
        path: path::VIDEO_DETAIL,
        query,
    })
}

/// playurl 请求的业务输入。
///
/// 与基线 `VideoHttp.videoUrl` 的参数一一对应。风控参数、固定常量与
/// 签名不在这里——它们由 [`play_url`] 按协议补齐，调用方不该有机会
/// 忘掉其中某一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayUrlParams {
    pub avid: Option<i64>,
    pub bvid: Option<String>,
    pub ep_id: Option<i64>,
    pub season_id: Option<i64>,
    pub cid: i64,
    /// 清晰度代码。
    pub qn: i64,
    pub video_type: VideoType,
    /// 未登录试看 1080P。
    pub try_look: bool,
    /// 音量均衡。
    pub voice_balance: bool,
    /// 多语言音轨（如 PGC 的国语/日语），基线 `cur_language`。
    pub language: Option<String>,
    /// 走降级接口。
    ///
    /// 基线只在 PGC 返回 `arc.is_drm == true` 时重试一次（见
    /// `v0.1.0:lib/http/video.dart`）：DRM 内容在主接口拿不到可播放流，降级接口
    /// 能给出非 DRM 的那一份。降级时整组 `biz_type`/`scene`/`from_client`
    /// /`drm_tech_type`/`app_id` 都要去掉——它们是主接口（playview）的
    /// 入参，降级接口不认。
    pub fallback: bool,
}

impl PlayUrlParams {
    /// 最小构造：UGC 只需 bvid + cid + qn。其余字段取基线默认值。
    #[must_use]
    pub fn ugc(bvid: impl Into<String>, cid: i64, qn: i64) -> Self {
        Self {
            avid: None,
            bvid: Some(bvid.into()),
            ep_id: None,
            season_id: None,
            cid,
            qn,
            video_type: VideoType::Ugc,
            try_look: false,
            voice_balance: false,
            language: None,
            fallback: false,
        }
    }

    /// 本次请求该用哪个接口路径。
    #[must_use]
    pub const fn api_path(&self) -> &'static str {
        match (self.video_type, self.fallback) {
            // UGC 的主接口与降级接口是同一个：基线的 fallbackApi 对 ugc
            // 填的就是 ugcUrl，降级路径实际只对 PGC/PUGV 有意义。
            (VideoType::Ugc, _) => path::PLAY_URL_UGC,
            (VideoType::Pgc | VideoType::Pugv, false) => path::PLAY_URL_OGV,
            (VideoType::Pgc, true) => path::PLAY_URL_PGC,
            (VideoType::Pugv, true) => path::PLAY_URL_PUGV,
        }
    }

    /// `biz_type` 的取值。UGC 没有这个参数。
    #[must_use]
    const fn biz_type(&self) -> Option<&'static str> {
        match self.video_type {
            VideoType::Ugc => None,
            VideoType::Pgc => Some("ogv"),
            VideoType::Pugv => Some("pugv"),
        }
    }

    /// 参数是否足以构成一个有意义的请求。
    ///
    /// 不是多余的防御：缺标识符时服务端返回的是普通业务错误码，调用链
    /// 上要回溯到「少传了一个 id」非常费劲，不如在构造处就拒绝。
    fn identifies_a_video(&self) -> bool {
        if self.cid <= 0 {
            return false;
        }
        match self.video_type {
            VideoType::Ugc => {
                self.avid.is_some() || self.bvid.as_deref().is_some_and(|s| !s.is_empty())
            }
            VideoType::Pgc | VideoType::Pugv => self.ep_id.is_some() || self.season_id.is_some(),
        }
    }
}

/// 构造 playurl 请求。
///
/// 纯函数：随机风控 token（`tokens`）与时间（`wts`）都由调用方注入，
/// 因此整个查询串连同签名可以被 golden fixture 逐项锁死
/// （`tests/playurl_golden.rs`）。若在这里就地取随机数与系统时间，
/// 请求的形状就只能靠肉眼比对。
///
/// 返回 `None` 表示参数不足以标识一个视频，见
/// [`PlayUrlParams::identifies_a_video`]。
#[must_use]
pub fn play_url(
    params: &PlayUrlParams,
    tokens: &RiskTokens,
    mixin_key: &str,
    wts: i64,
) -> Option<PreparedRequest> {
    if !params.identifies_a_video() {
        return None;
    }

    let mut query: Vec<(String, String)> = Vec::with_capacity(20);
    let mut put = |k: &str, v: String| query.push((k.to_owned(), v));

    if let Some(avid) = params.avid {
        put("avid", avid.to_string());
    }
    if let Some(bvid) = &params.bvid {
        put("bvid", bvid.clone());
    }
    if let Some(ep_id) = params.ep_id {
        put("ep_id", ep_id.to_string());
    }
    if let Some(season_id) = params.season_id {
        put("season_id", season_id.to_string());
    }

    put("cid", params.cid.to_string());
    put("qn", params.qn.to_string());
    // fnval 4048：请求服务端返回全部可用格式（DASH + 各编码 + HDR/杜比）。
    // 基线注释为「获取所有格式的视频」，是一组位标志的并，不是魔数。
    put("fnval", "4048".to_owned());
    put("fourk", "1".to_owned());
    put("fnver", "0".to_owned());
    put("voice_balance", i32::from(params.voice_balance).to_string());
    put("gaia_source", risk::GAIA_SOURCE.to_owned());
    // 基线的 `true.toString()` 是 "true"，签名覆盖的也是这个字面量，
    // 不能写成 1。
    put("isGaiaAvoided", "true".to_owned());
    put("web_location", risk::WEB_LOCATION.to_string());

    if !params.fallback
        && let Some(biz_type) = params.biz_type()
    {
        put("biz_type", biz_type.to_owned());
        put("scene", "normal".to_owned());
        put("from_client", "BROWSER".to_owned());
        put("drm_tech_type", "0".to_owned());
        put("app_id", "100".to_owned());
    }

    if params.try_look {
        put("try_look", "1".to_owned());
    }

    put("dm_img_list", risk::DM_IMG_LIST.to_owned());
    put("dm_img_str", tokens.dm_img_str.clone());
    put("dm_cover_img_str", tokens.dm_cover_img_str.clone());
    put("dm_img_inter", risk::DM_IMG_INTER.to_owned());

    if let Some(language) = &params.language {
        put("cur_language", language.clone());
    }

    put("wts", wts.to_string());

    query.sort_by(|a, b| a.0.cmp(&b.0));
    let w_rid = wbi::sign(&query, mixin_key);
    query.push(("w_rid".to_owned(), w_rid));

    Some(PreparedRequest {
        path: params.api_path(),
        query,
    })
}

/// 待发送的**写**请求。
///
/// 与 [`PreparedRequest`] 分开两个类型，而不是给它加一个 `Option<body>`：
/// 写请求必须带 [`Idempotency`]，分开之后「忘了定级」在类型上就不成立
/// （ADR-013 决策二）。
///
/// **csrf 不在这里。** 它由 [`crate::client::send_write`] 从
/// [`crate::http::RequestContext`] 按 [`PreparedWrite::csrf`] 指定的位置
/// 补上，是全仓库唯一的注入点（ADR-013 决策四）。因此本结构是**纯业务
/// 参数**，可以原样写进请求快照而不含任何凭据——这正是 ADR-013 决策六
/// 要的那份对照物。
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedWrite {
    pub path: &'static str,
    /// 查询串。**写请求也可能有**：`sortFollowTag` 就把
    /// `x-bili-device-req-json` 放在 URL 上而不是表单里。
    ///
    /// 多数写操作是空的；留着是因为「参数在体里」只是惯例，不是协议保证，
    /// 发现一条例外就得整条链路改一遍，不如一开始就带上。
    pub query: Vec<(String, String)>,
    /// 请求体。顺序即发送顺序，被请求快照钉住。
    pub body: WriteBody,
    /// csrf 补在哪里。见 [`CsrfIn`]。
    pub csrf: CsrfIn,
    /// 这条写操作重发安全不安全。
    pub idempotency: Idempotency,
}

/// 写请求的体。
///
/// 两种都是真实存在的形态，**不能统一**（ADR-013 决策一）：调用点显式写
/// `Headers.formUrlEncodedContentType` 的是表单，没写的那些吃的是 dio
/// 的默认值——`BaseOptions` 里没设 `contentType`，于是默认 JSON
/// （`v0.1.0:lib/http/init.dart`）。`roomEntryAction` 正是后者。
#[derive(Debug, Clone, PartialEq)]
pub enum WriteBody {
    /// `application/x-www-form-urlencoded`。
    Form(Vec<(String, String)>),
    /// `application/json`。用 [`serde_json::Value`] 而不是已序列化的字符串：
    /// csrf 要能被注入进去，而往一段字符串里插字段只能靠拼接。
    Json(serde_json::Value),
    /// `multipart/form-data`，用于图片上传（ADR-015 决策一）。
    ///
    /// 文件放的是**引用**而不是字节，两个原因：
    ///
    /// - 整读会 OOM。一张 4K 截图十几 MB，低端机上扛不住；放引用才能让
    ///   传输层流式读（决策五）。
    /// - 本结构要能原样写进请求面快照（ADR-013 决策六），而文件内容显然
    ///   不能进快照。放引用之后快照记的是「这里有一个文件，字段名
    ///   `file_up`」——那正是请求**形状**，文件内容不是形状的一部分。
    Multipart {
        /// 普通表单字段。csrf 由 [`crate::client::send_write`] 追加到这里。
        fields: Vec<(String, String)>,
        file: UploadFile,
    },
}

/// multipart 里的那个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadFile {
    /// 表单里的字段名。两条上传接口**不一样**：`/x/upload/web/image` 是
    /// `file`，`/x/dynamic/feed/draw/upload_bfs` 是 `file_up`。给错的表现是
    /// 服务端回 `code 0` 却没有 url，不报错。
    pub field: &'static str,
    /// 本地文件路径。
    ///
    /// **必须是真实路径，不能是 Android 的 SAF uri**（`content://...`）。
    /// 这不是本次新增的约束：基线 `MultipartFile.fromFile(path)` 要的同样是
    /// 真实路径。当前四个调用点的路径都来自 `image_picker` /
    /// `image_cropper`，两者都会先把选中的内容复制到应用缓存目录。将来若有
    /// 调用点直接拿到 uri，由**它**负责先落成文件（ADR-015 决策二）。
    pub path: String,
}

/// csrf 补在请求的哪个位置。
///
/// 基线把它散在 126 处，位置并不统一：绝大多数在表单里，`roomEntryAction`
/// 在查询串里，APP 端接口则根本没有 csrf（走 `access_key` + APP 签名）。
/// 做成枚举而不是一个 `bool`，是因为「补错位置」与「没补」表现完全一样
/// ——服务端都回 `-111`，看起来像协议问题。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsrfIn {
    /// 补进请求体。表单体追加一个字段，JSON 体插入一个键。
    Body,
    /// 补进查询串。例：`roomEntryAction`。
    Query,
    /// 同时补入表单体的 `csrf` 与 `csrf_token`，不动查询串。
    ///
    /// 这是**消息中心一整片接口的形态**（`v0.1.0:lib/http/msg.dart` 里的
    /// `delMsgfeed`、`msgSetNotice`、`setMsgDnd`、`setPushSs`……）：同一个
    /// token 在体里出现两次，字段名不同。看起来像冗余，但两个都得给——
    /// 少了 `csrf_token` 服务端回 `-111`，与完全不带时的表现一样。
    ///
    /// 与 [`Self::BodyAndQueryWithToken`] 的区别只在**查询串动不动**：
    /// 那条是动态投票接口，三个位置都要。合并成一个带参数的变体，等于
    /// 让每个调用点答一遍「要不要带查询串」，而答案由接口定，不由调用点定。
    BodyWithToken,
    /// 同时补入请求体与查询串的 `csrf`，**不补 `csrf_token`**。
    ///
    /// 目前只有删除系统通知（`/x/sys-msg/del_notify_list`）这一条：它的体
    /// 是 JSON，查询串里还要再带一份。
    BodyAndQuery,
    /// 同时补入 JSON 体的 `csrf` 与 `csrf_token`，并补入查询串。动态投票
    /// 接口在三个位置重复校验同一 token。
    BodyAndQueryWithToken,
    /// 补进请求体，但字段名由接口定。
    ///
    /// 目前只有登出（`/login/exit/v2`）这一条：它要的是 `biliCSRF`。
    /// 不把它并进 [`Self::Body`] 再传个名字，是因为绝大多数接口的键名
    /// 就是 `csrf`，多一个参数等于每个调用点都要答一遍"叫什么"。
    BodyNamed(&'static str),
    /// 不带。APP 端接口（`app.bilibili.com`）用 `access_key` 鉴权，
    /// 带上 csrf 既无用也让请求面与基线对不上。
    None,
}

impl PreparedWrite {
    /// 最常见的形态：只有表单，没有查询串，csrf 补进表单。
    #[must_use]
    pub fn form_only(
        path: &'static str,
        form: Vec<(String, String)>,
        idempotency: Idempotency,
    ) -> Self {
        Self {
            path,
            query: Vec::new(),
            body: WriteBody::Form(form),
            csrf: CsrfIn::Body,
            idempotency,
        }
    }

    /// 表单字段。JSON 体返回 `None`——调用方要么是测试在断言形状，要么
    /// 就是走错了分支，两种情况下给一个空切片都会把问题藏起来。
    #[must_use]
    pub fn form_fields(&self) -> Option<&[(String, String)]> {
        match &self.body {
            WriteBody::Form(f) => Some(f),
            // multipart 的普通字段也是表单字段，请求快照要钉住它们。
            WriteBody::Multipart { fields, .. } => Some(fields),
            WriteBody::Json(_) => None,
        }
    }

    /// 拼成 `k=v&k=v` 形式。与 [`PreparedRequest::query_string`] 一样，
    /// 仅用于测试断言。JSON 体拼出来的是它的紧凑序列化。
    #[must_use]
    pub fn form_string(&self) -> String {
        match &self.body {
            WriteBody::Form(form) => form
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&"),
            WriteBody::Json(v) => v.to_string(),
            // 文件只记字段名与一个占位，**不记路径**：路径带着作者机器的
            // 目录结构，写进 fixture 之后换台机器就对不上（ADR-015 决策一）。
            WriteBody::Multipart { fields, file } => {
                let mut parts: Vec<String> =
                    fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
                parts.push(format!("{}=<file>", file.field));
                parts.join("&")
            }
        }
    }
}

impl PreparedRequest {
    /// 拼成 `k=v&k=v` 形式。仅用于调试与测试断言；真正发送时由传输层
    /// 自行编码，避免这里的编码口径与传输层不一致。
    #[must_use]
    pub fn query_string(&self) -> String {
        self.query
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&")
    }
}

/// 复现旧 APP 拦截器：只发送非空账号 token，并在补 token 后签名。
/// Cookie 不参与 APP 鉴权；请求是否登录只取决于本次注入的 access_key。
pub(crate) fn sign_app_query(
    mut query: Vec<(String, String)>,
    access_key: Option<&str>,
    appkey: &str,
    appsec: &str,
    ts: i64,
) -> Vec<(String, String)> {
    if let Some(key) = access_key.filter(|key| !key.is_empty()) {
        query.push(("access_key".to_owned(), key.to_owned()));
    }
    bili_protocol::app_sign::sign(&query, appkey, appsec, ts)
}

#[cfg(test)]
// 测试里 expect 是正确做法：前提不成立时就该崩掉并指出原因。
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    // 与 bili-protocol 的 fixture 同源的占位 key（非真实凭据）。
    const MIXIN_KEY: &str = "ea1db124af3c7062474693fa704f4ff8";

    #[test]
    fn signs_and_appends_w_rid() {
        let req = super::video_detail("BV1L94y1H7CV", MIXIN_KEY, 1_702_204_169)
            .expect("非空 bvid 必须能构造请求");
        assert_eq!(req.path, path::VIDEO_DETAIL);

        let keys: Vec<&str> = req.query.iter().map(|(k, _)| k.as_str()).collect();
        // w_rid 必须在最后：它是对前面所有参数的签名，混进排序里会让
        // 「签名覆盖了什么」变得不可一眼看清。
        assert_eq!(keys, ["bvid", "wts", "w_rid"]);
    }

    #[test]
    fn signature_is_deterministic_for_fixed_wts() {
        let a = super::video_detail("BV1L94y1H7CV", MIXIN_KEY, 1_702_204_169);
        let b = super::video_detail("BV1L94y1H7CV", MIXIN_KEY, 1_702_204_169);
        assert_eq!(a, b, "相同输入必须产出相同签名，否则无法被 fixture 锁死");
    }

    #[test]
    fn different_wts_changes_signature() {
        let a = super::video_detail("BV1L94y1H7CV", MIXIN_KEY, 1_702_204_169);
        let b = super::video_detail("BV1L94y1H7CV", MIXIN_KEY, 1_702_204_170);
        assert_ne!(a, b, "wts 参与签名，变化必须反映到 w_rid");
    }

    #[test]
    fn empty_bvid_is_rejected() {
        assert!(super::video_detail("", MIXIN_KEY, 1).is_none());
    }
}
