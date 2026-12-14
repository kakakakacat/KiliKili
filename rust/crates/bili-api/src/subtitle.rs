//! 字幕文件（`subtitle_url` 指向的 JSON）的解析。
//!
//! 形如 `{"font_size":..., "body":[{"from":1.2,"to":3.4,"content":"..."}]}`。
//! 基线只看 `body`（`VideoHttp.getSubtitles` 的 `res.data?['body'] case List`），
//! 其余字段（字号、背景色、位置）没有消费方。
//!
//! 入参是**响应正文**，不是已解出的对象：这条路径的意义就在于界面不
//! 必解这份 JSON——一个长视频的字幕有几千条，基线为此把转换放进了
//! `compute`（isolate）。

use bili_domain::download_task::http_to_https;
use bili_domain::download_update::{LocalSubtitle, sort_subtitles};
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::subtitle::SubtitleCue;
use serde_json::Value;

use crate::http::{HttpTransport, RequestContext};
use crate::video_page::{PlayInfoTarget, VideoRef};

/// 下字幕文件时带的头（基线 `Constants.baseHeaders`，不带账号）。
#[cfg(feature = "reqwest-transport")]
pub(crate) const SUBTITLE_HEADERS: [(&str, &str); 3] = [
    ("env", "prod"),
    ("app-key", "android64"),
    ("x-bili-aurora-zone", "sh001"),
];

/// 同一次播放信息请求还带上次观看的分 P，避免为续播提示重复发请求。
#[derive(Debug)]
pub struct OnlineTracks {
    pub tracks: Vec<LocalSubtitle>,
    pub last_play_cid: Option<i64>,
}

/// 在线播放的字幕轨（#822，基线 `VideoDetailController._queryPlayInfo`）。
///
/// 播放信息（`play_ctx`，基线固定主账号）给了非空列表就用它、按基线排序；
/// 列表为空且主账号未登录时改问 `DmView`（`dm_ctx`，grpc 上下文）；否则没有
/// 字幕。注意与离线更新那条（`subtitle_source`）不同：那边「给了空列表」也算
/// 有，这里照基线只认非空。
///
/// # Errors
/// 播放信息或 `DmView` 请求失败。界面只当没有字幕（基线 `DmView` 失败时
/// 弹一条提示，播放信息失败时什么都不做）。
#[allow(clippy::too_many_arguments)]
pub async fn fetch_tracks<T: HttpTransport>(
    transport: &T,
    play_ctx: &RequestContext,
    dm_ctx: &RequestContext,
    bvid: &str,
    cid: i64,
    mixin_key: &str,
    wts: i64,
    main_logged_in: bool,
) -> Result<OnlineTracks, DomainError> {
    let target = PlayInfoTarget {
        video: VideoRef {
            aid: None,
            bvid: Some(bvid.to_owned()),
        },
        cid,
        season_id: None,
        ep_id: None,
    };
    let play =
        crate::video_page::fetch_play_info(transport, play_ctx, &target, mixin_key, wts).await?;
    let result = |tracks| OnlineTracks {
        tracks,
        last_play_cid: play.last_play_cid,
    };
    let list = play.subtitles.unwrap_or_default();
    if !list.is_empty() {
        let mut out: Vec<LocalSubtitle> = list
            .iter()
            .map(|s| {
                LocalSubtitle::from_play_info(
                    s.id,
                    s.lan.as_deref(),
                    s.lan_doc.as_deref(),
                    s.subtitle_url.as_deref(),
                    s.kind,
                )
            })
            .collect();
        sort_subtitles(&mut out);
        return Ok(result(out));
    }
    if main_logged_in {
        return Ok(result(Vec::new()));
    }
    let Some(aid) = bili_protocol::bvid::bv_to_av(bvid) else {
        return Ok(result(Vec::new()));
    };
    // `DmView` 解出来时已按基线排好（`dm_view::parse_subtitles`）。
    let list = crate::grpc_danmaku::fetch_subtitles(transport, dm_ctx, aid, cid).await?;
    Ok(result(
        list.iter().map(LocalSubtitle::from_dm_view).collect(),
    ))
}

/// 取一条字幕的 JSON，直接给出条目（#889：字幕改成自己画，不再转 WebVTT
/// 交给 mpv）。请求头同离线下载那条（[`SUBTITLE_HEADERS`]）。
///
/// # Errors
/// 网络失败、非 200、JSON 解析失败（见 [`parse_cues`]）或没有 `body`。
#[cfg(feature = "reqwest-transport")]
pub async fn fetch_cues(
    config: &crate::http::TransportConfig,
    url: &str,
) -> Result<Vec<SubtitleCue>, String> {
    let body = fetch_body(config, url).await?;
    crate::download::offline::subtitle_cues(&body)
}

#[cfg(feature = "reqwest-transport")]
async fn fetch_body(config: &crate::http::TransportConfig, url: &str) -> Result<String, String> {
    let client = crate::transport_reqwest::client(config).map_err(|e| e.to_string())?;
    let mut req = client.get(http_to_https(url));
    for (k, v) in SUBTITLE_HEADERS {
        req = req.header(k, v);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if resp.status() != reqwest::StatusCode::OK {
        return Err(format!("字幕请求返回 {}", resp.status()));
    }
    resp.text().await.map_err(|e| e.to_string())
}

/// 取一条字幕的 JSON 并转成 WebVTT，交给播放器（基线 `VideoHttp.getSubtitles`
/// + `json2Vtt`）。请求头同离线下载那条（[`SUBTITLE_HEADERS`]）。
///
/// # Errors
/// 网络失败、非 200、或 JSON 解析失败（见 [`parse_cues`]）。
#[cfg(feature = "reqwest-transport")]
pub async fn fetch_vtt(config: &crate::http::TransportConfig, url: &str) -> Result<String, String> {
    let body = fetch_body(config, url).await?;
    crate::download::offline::subtitle_vtt(&body)
}

/// 解析字幕文件正文。
///
/// 返回 `None` 表示响应里没有 `body` 数组——基线此时返回 null（不是错误，
/// 也不是空字幕）。
///
/// # Errors
/// 不是合法 JSON，或某一条缺 `from`/`to`/`content`、类型不对时返回
/// `Protocol`。基线在这些情况下会抛（`null.trim()`、`null ~/ 3600`），
/// 结果同样是没有字幕。
pub fn parse_cues(body: &str) -> Result<Option<Vec<SubtitleCue>>, DomainError> {
    let root: Value = serde_json::from_str(body)
        .map_err(|e| DomainError::new(ErrorKind::Protocol, format!("字幕不是合法 JSON: {e}")))?;
    let Some(items) = root.get("body").and_then(Value::as_array) else {
        return Ok(None);
    };

    let mut cues = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let number = |key: &str| -> Result<f64, DomainError> {
            item.get(key).and_then(Value::as_f64).ok_or_else(|| {
                DomainError::new(ErrorKind::Protocol, format!("第 {index} 条字幕缺 {key}"))
            })
        };
        let content = item
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                DomainError::new(ErrorKind::Protocol, format!("第 {index} 条字幕缺 content"))
            })?
            .to_owned();

        cues.push(SubtitleCue {
            from: number("from")?,
            to: number("to")?,
            content,
        });
    }
    Ok(Some(cues))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::parse_cues;

    #[test]
    fn parses_the_body_array() {
        let json = r#"{"font_size":0.4,"body":[
            {"from":1.2,"to":3.45,"location":2,"content":"第一句"},
            {"from":4,"to":5,"content":"第二句"}
        ]}"#;
        let cues = parse_cues(json).expect("合法").expect("有 body");
        assert_eq!(cues.len(), 2);
        assert!((cues[0].from - 1.2).abs() < f64::EPSILON);
        assert!((cues[1].to - 5.0).abs() < f64::EPSILON);
        assert_eq!(cues[0].content, "第一句");
    }

    #[test]
    fn missing_body_is_not_an_error() {
        // 基线此时返回 null，调用方当作「没有字幕」。
        assert!(parse_cues(r#"{"font_size":0.4}"#).expect("合法").is_none());
    }

    #[test]
    fn empty_body_is_an_empty_list() {
        assert_eq!(
            parse_cues(r#"{"body":[]}"#)
                .expect("合法")
                .expect("有 body"),
            vec![]
        );
    }

    #[test]
    fn a_cue_without_content_is_an_error() {
        // 基线会在 `item['content'].trim()` 上抛。
        assert!(parse_cues(r#"{"body":[{"from":1,"to":2}]}"#).is_err());
    }

    #[test]
    fn a_cue_without_timing_is_an_error() {
        assert!(parse_cues(r#"{"body":[{"to":2,"content":"x"}]}"#).is_err());
    }

    #[test]
    fn malformed_json_is_an_error() {
        assert!(parse_cues("not json").is_err());
    }
}
