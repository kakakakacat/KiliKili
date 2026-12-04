//! 私信 `content` JSON → [`MsgBody`]，以及发送时的 JSON 组装（issue #550）。
//!
//! 实体与纯规则在 [`bili_domain::im_content`]，这里只管 JSON：逐类取字段，
//! 取法照基线 `chat_item.dart` 的各个 `msgType*` 分支。
//!
//! ## 「必需字段」是怎么定的
//!
//! 基线在 `try` 里**当场**构建 Widget，`Text(content['title'])` 这类拿到
//! `null` 会抛、被 `catch` 住，整条消息退成原文 + 错误（`def(err:)`）。
//! 这里把这些位置定为必需字段，缺了返回 [`MsgBody::failed`]，效果一致。
//! 基线里写成 `?? ""`、`as String?`、或放在点击回调 / `LayoutBuilder`
//! 里延后求值的字段，这里一律可缺——缺了不该让整张卡变成原文。
//!
//! ## 字符串插值
//!
//! 基线「作者」一类字段是 `'${content['author']}'` 直接插值的：值可能是
//! 数字，缺了会印出 `null`。[`interp`] 照抄这一行为（含 `null`），不擅自
//! 「修好」——修不修是界面文案的决定，不该在搬家时顺手改。

use bili_core::display_format;
use bili_domain::im::MsgKind;
use bili_domain::im_content::{
    MsgBody, MsgCard, MsgMultiCard, MsgNotify, MsgNotifyJump, MsgNotifyModule, MsgPicture,
    MsgPictureCard, MsgSubCard, MsgTarget, MsgTargetKind, TextSegmenter, author_line, share_source,
    share_v2_type_name, sub_card_target,
};
use bili_domain::im_share::{self, ShareCard};
use serde_json::{Map, Value};

/// 按种类解一条消息的内容。`segmenter` 用这一页的表情表建好。
#[must_use]
pub fn parse_body(kind: MsgKind, content: &str, segmenter: &TextSegmenter) -> MsgBody {
    // 撤回与不支持的种类基线直接画原文，不看内容。
    if matches!(kind, MsgKind::DrawBack | MsgKind::Unsupported) {
        return MsgBody::fallback();
    }
    let value: Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(e) => return MsgBody::failed(format!("content 不是 JSON: {e}")),
    };
    let Some(obj) = value.as_object() else {
        return MsgBody::failed("content 不是对象");
    };
    let parsed = match kind {
        MsgKind::Text => text(obj, segmenter),
        MsgKind::Picture => picture(obj),
        MsgKind::ShareV2 => Ok(share_v2(obj)),
        MsgKind::NotifyMsg => notify(obj),
        MsgKind::VideoCard => Ok(video_card(obj, segmenter)),
        MsgKind::ArticleCard => Ok(article_card(obj)),
        MsgKind::PictureCard => picture_card(obj),
        MsgKind::CommonShareCard => Ok(common_share_card(obj)),
        MsgKind::TipMessage => tip(obj),
        MsgKind::Unnamed16 => multi_card(obj),
        MsgKind::DrawBack | MsgKind::Unsupported => Ok(MsgBody::fallback()),
    };
    parsed.unwrap_or_else(MsgBody::failed)
}

/// 发送文字消息时的 `content`。基线 `jsonEncode({"content": message})`。
#[must_use]
pub fn encode_text(text: &str) -> String {
    let mut m = Map::new();
    m.insert("content".to_owned(), Value::from(text));
    Value::Object(m).to_string()
}

/// 发送图片消息时的 `content`。
///
/// 键序照基线的字面量（url、height、width、imageType、original、size）
/// 手工拼：`serde_json` 没开 `preserve_order`，`Map` 会按字母排序。服务端
/// 大概率不在乎键序，但发出去的字节与基线逐字相同更好对照抓包。
#[must_use]
pub fn encode_picture(
    url: &str,
    width: Option<i64>,
    height: Option<i64>,
    image_type: &str,
    size: Option<f64>,
) -> String {
    format!(
        r#"{{"url":{},"height":{},"width":{},"imageType":{},"original":1,"size":{}}}"#,
        Value::from(url),
        height.map_or(Value::Null, Value::from),
        width.map_or(Value::Null, Value::from),
        Value::from(image_type),
        size.map_or(Value::Null, dart_double),
    )
}

/// 「分享至消息」那张卡片的 `content`（issue #552）。
///
/// 键序照基线各调用点的字面量手工拼（理由同 [`encode_picture`]）；可空
/// 字段写 `null`、动态卡的 `thumb` 空了省键，见 [`bili_domain::im_share`]。
#[must_use]
pub fn encode_share(card: &ShareCard) -> String {
    let s = |v: &str| Value::from(v);
    let opt = |v: &Option<String>| v.as_deref().map_or(Value::Null, Value::from);
    let n = |v: i64| Value::from(v.to_string());
    let fields: Vec<(&str, Value)> = match card {
        ShareCard::Video {
            aid,
            title,
            cover,
            author_name,
            author_mid,
        } => vec![
            ("id", n(*aid)),
            ("title", s(title)),
            ("headline", s(title)),
            ("source", Value::from(share_source::VIDEO)),
            ("thumb", s(cover)),
            ("author", s(author_name)),
            ("author_id", n(*author_mid)),
        ],
        ShareCard::Pgc {
            ep_id,
            title,
            url,
            cover,
            type_label,
        } => vec![
            ("id", n(*ep_id)),
            ("title", s(title)),
            ("url", opt(url)),
            ("headline", s(title)),
            ("source", Value::from(share_source::PGC_EP)),
            ("thumb", opt(cover)),
            ("source_desc", opt(type_label)),
        ],
        ShareCard::Dynamic {
            source,
            id,
            title,
            thumb,
            author_name,
            author_mid,
        } => {
            let mut v = vec![
                ("id", s(id)),
                ("title", s(title)),
                ("headline", s("")),
                ("source", Value::from(source.source())),
            ];
            if let Some(thumb) = thumb {
                v.push(("thumb", s(thumb)));
            }
            v.push(("author", opt(author_name)));
            v.push(("author_id", n(*author_mid)));
            v
        }
        ShareCard::Article {
            id,
            headline,
            cover,
            author_name,
            author_mid,
        } => vec![
            ("id", s(id)),
            ("title", s(im_share::ARTICLE_TITLE)),
            ("headline", s(headline)),
            ("source", Value::from(share_source::ARTICLE)),
            ("thumb", s(cover)),
            ("author", opt(author_name)),
            ("author_id", n(*author_mid)),
        ],
        ShareCard::Live {
            room_id,
            cover,
            title,
            url,
            anchor_mid,
            anchor_name,
        } => vec![
            ("cover", s(cover)),
            ("sourceID", n(*room_id)),
            ("title", s(title)),
            ("url", s(url)),
            ("authorID", n(*anchor_mid)),
            ("source", s(im_share::LIVE_SOURCE)),
            ("desc", s(title)),
            ("author", opt(anchor_name)),
        ],
    };
    let body: Vec<String> = fields
        .into_iter()
        .map(|(k, v)| format!("{}:{v}", Value::from(k)))
        .collect();
    format!("{{{}}}", body.join(","))
}

/// 撤回消息的 `content`：被撤回那条的 `msg_key`，不是 JSON。
#[must_use]
pub fn encode_draw_back(msg_key: i64) -> String {
    msg_key.to_string()
}

/// Dart 的 `jsonEncode(double)` 总带小数点（`12.0`）；`serde_json` 对
/// `f64` 也是这样写的，直接用即可。非有限值 Dart 会抛，这里写 `null`。
fn dart_double(v: f64) -> Value {
    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
}

type Obj = Map<String, Value>;

fn req_str<'a>(obj: &'a Obj, key: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("缺少字段 {key}"))
}

fn opt_str(obj: &Obj, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn non_empty(obj: &Obj, key: &str) -> Option<String> {
    opt_str(obj, key).filter(|s| !s.is_empty())
}

/// Dart 字符串插值的样子：`null` 印成 `null`，数字按原样。
fn interp(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "null".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// `id` 可能是数字也可能是字符串，基线 `.toString()` / 原样传。
fn id_text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// 数字或数字字符串 → i64。基线 `int.tryParse` / `int.parse`。
fn int_of(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn text(obj: &Obj, segmenter: &TextSegmenter) -> Result<MsgBody, String> {
    Ok(MsgBody {
        text: segmenter.segment(req_str(obj, "content")?),
        ..MsgBody::default()
    })
}

fn picture(obj: &Obj) -> Result<MsgBody, String> {
    let num = |key: &str| {
        obj.get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("缺少字段 {key}"))
    };
    Ok(MsgBody {
        picture: Some(MsgPicture {
            target: MsgTarget::url(MsgTargetKind::Image, req_str(obj, "url")?),
            url: req_str(obj, "url")?.to_owned(),
            width: num("width")?,
            height: num("height")?,
        }),
        ..MsgBody::default()
    })
}

/// 分享 V2（7）。`source` 只认数字——基线 `switch` 的 `case 5:` 不匹配
/// 字符串 `"5"`，那种会落进「不支持」。
fn share_v2(obj: &Obj) -> MsgBody {
    let source_value = obj.get("source");
    let source = source_value.and_then(Value::as_i64);
    let id = obj.get("id");
    let thumb = opt_str(obj, "thumb");
    let target = match source {
        Some(share_source::ALBUM) => MsgTarget {
            kind: MsgTargetKind::DynamicRid,
            id: id_text(id),
            ..MsgTarget::default()
        },
        Some(share_source::VIDEO) => {
            let aid = int_of(id);
            let bvid = opt_str(obj, "bvid").or_else(|| aid.and_then(bili_protocol::bvid::av_to_bv));
            MsgTarget {
                kind: MsgTargetKind::Video,
                aid,
                bvid,
                cover: thumb.clone(),
                ..MsgTarget::default()
            }
        }
        Some(share_source::ARTICLE) => MsgTarget {
            kind: MsgTargetKind::Article,
            id: id_text(id),
            ..MsgTarget::default()
        },
        Some(share_source::DYNAMIC) => MsgTarget {
            kind: MsgTargetKind::Dynamic,
            id: id_text(id),
            ..MsgTarget::default()
        },
        Some(share_source::PGC_EP) => MsgTarget {
            kind: MsgTargetKind::Pgc,
            num_id: int_of(id),
            ..MsgTarget::default()
        },
        _ => MsgTarget {
            kind: MsgTargetKind::UnsupportedShare,
            source: Some(interp(source_value)),
            ..MsgTarget::default()
        },
    };
    let headline = if source == Some(share_source::ARTICLE) {
        non_empty(obj, "headline")
    } else {
        None
    };
    let subtitle = match obj.get("author") {
        None | Some(Value::Null) => None,
        author => Some(author_line(&interp(author), share_v2_type_name(source))),
    };
    MsgBody {
        card: Some(MsgCard {
            cover: thumb,
            title: opt_str(obj, "title"),
            headline,
            subtitle,
            target,
            ..MsgCard::default()
        }),
        ..MsgBody::default()
    }
}

/// 视频卡（11）。
///
/// `times == 0` 判失效；`times` 缺省时基线 `formatDuration(null)` 给
/// `00:00`、不算失效，照抄。
fn video_card(obj: &Obj, segmenter: &TextSegmenter) -> MsgBody {
    let times = obj.get("times").and_then(Value::as_f64);
    let invalid = times == Some(0.0);
    // 基线浮点秒走三位小数的分支；卡片上的时长恒为整数秒，按整数处理。
    #[allow(clippy::cast_possible_truncation)]
    let duration = (!invalid).then(|| display_format::duration(times.unwrap_or(0.0) as i64));
    let cover = opt_str(obj, "cover");
    let attach = obj
        .get("attach_msg")
        .and_then(Value::as_object)
        .and_then(|a| a.get("content"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| segmenter.segment(s))
        .unwrap_or_default();
    MsgBody {
        card: Some(MsgCard {
            cover: cover.clone(),
            title: opt_str(obj, "title"),
            invalid,
            duration,
            attach,
            target: MsgTarget {
                kind: MsgTargetKind::Video,
                bvid: opt_str(obj, "bvid"),
                cover,
                ..MsgTarget::default()
            },
            ..MsgCard::default()
        }),
        ..MsgBody::default()
    }
}

/// 专栏卡（12）。
fn article_card(obj: &Obj) -> MsgBody {
    let covers = obj
        .get("image_urls")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    MsgBody {
        card: Some(MsgCard {
            covers,
            title: non_empty(obj, "title"),
            summary: non_empty(obj, "summary"),
            target: MsgTarget {
                kind: MsgTargetKind::Article,
                id: id_text(obj.get("rid")),
                ..MsgTarget::default()
            },
            ..MsgCard::default()
        }),
        ..MsgBody::default()
    }
}

/// 通用分享卡（14）。基线只画直播这一种，其余画原文。
fn common_share_card(obj: &Obj) -> MsgBody {
    if obj.get("source").and_then(Value::as_str) != Some("直播") {
        return MsgBody::fallback();
    }
    MsgBody {
        card: Some(MsgCard {
            cover: opt_str(obj, "cover"),
            title: opt_str(obj, "title"),
            subtitle: Some(author_line(&interp(obj.get("author")), Some("直播"))),
            target: MsgTarget {
                kind: MsgTargetKind::LiveRoom,
                num_id: int_of(obj.get("sourceID")),
                ..MsgTarget::default()
            },
            ..MsgCard::default()
        }),
        ..MsgBody::default()
    }
}

/// 通知消息（10）。
fn notify(obj: &Obj) -> Result<MsgBody, String> {
    let modules = match obj.get("modules") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => list
            .iter()
            .map(|m| {
                let m = m.as_object().ok_or("modules 里不是对象")?;
                Ok(MsgNotifyModule {
                    title: req_str(m, "title")?.to_owned(),
                    detail: req_str(m, "detail")?.to_owned(),
                })
            })
            .collect::<Result<_, String>>()?,
        Some(_) => return Err("modules 不是列表".to_owned()),
    };
    let jumps = ["", "_2", "_3"]
        .iter()
        .filter_map(|suffix| {
            let uri = non_empty(obj, &format!("jump_uri{suffix}"))?;
            Some(MsgNotifyJump {
                text: non_empty(obj, &format!("jump_text{suffix}")),
                target: MsgTarget::url(MsgTargetKind::Scheme, uri),
            })
        })
        .collect();
    Ok(MsgBody {
        notify: Some(MsgNotify {
            title: req_str(obj, "title")?.to_owned(),
            text: non_empty(obj, "text"),
            modules,
            jumps,
        }),
        ..MsgBody::default()
    })
}

/// 图片卡（13）。
fn picture_card(obj: &Obj) -> Result<MsgBody, String> {
    let target = match obj.get("jump_url") {
        None | Some(Value::Null) => MsgTarget::none(),
        Some(Value::String(u)) if u.is_empty() => MsgTarget::none(),
        Some(Value::String(u)) => MsgTarget::url(MsgTargetKind::Scheme, u.clone()),
        Some(_) => return Err("jump_url 不是字符串".to_owned()),
    };
    Ok(MsgBody {
        picture_card: Some(MsgPictureCard {
            pic_url: opt_str(obj, "pic_url"),
            target,
        }),
        ..MsgBody::default()
    })
}

/// 提示条（18）：`content` 又是一段 JSON 串，里面是 `[{text}]`。
fn tip(obj: &Obj) -> Result<MsgBody, String> {
    let inner: Value = serde_json::from_str(req_str(obj, "content")?)
        .map_err(|e| format!("提示条内容不是 JSON: {e}"))?;
    let list = inner.as_array().ok_or("提示条内容不是列表")?;
    let lines: Vec<String> = list
        .iter()
        .map(|e| interp(e.as_object().and_then(|o| o.get("text"))))
        .collect();
    Ok(MsgBody {
        tip: Some(lines.join("\n")),
        ..MsgBody::default()
    })
}

/// 16 号多子卡。
fn multi_card(obj: &Obj) -> Result<MsgBody, String> {
    let main_title = req_str(obj, "main_title")?.to_owned();
    let cards = obj
        .get("sub_cards")
        .and_then(Value::as_array)
        .ok_or("缺少字段 sub_cards")?;
    let sub_cards = cards
        .iter()
        .map(|c| {
            let c = c.as_object().ok_or("sub_cards 里不是对象")?;
            let cover = opt_str(c, "cover_url");
            // 基线在点击时才读 jump_url；缺了按空地址当网页，不让整张卡失败。
            let jump = opt_str(c, "jump_url").unwrap_or_default();
            Ok(MsgSubCard {
                target: sub_card_target(&jump, cover.as_deref()),
                cover,
                field1: req_str(c, "field1")?.to_owned(),
                field2: req_str(c, "field2")?.to_owned(),
                field3: req_str(c, "field3")?.to_owned(),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(MsgBody {
        multi_card: Some(MsgMultiCard {
            main_title,
            sub_cards,
        }),
        ..MsgBody::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segmenter(emotes: &[bili_domain::im::ImEmote]) -> TextSegmenter {
        TextSegmenter::new(emotes)
    }

    #[test]
    fn encoded_text_and_picture_match_the_baseline_literals() {
        assert_eq!(encode_text("你好\"x"), r#"{"content":"你好\"x"}"#);
        assert_eq!(
            encode_picture("https://i0/a.png", Some(10), Some(20), "png", Some(123.0)),
            r#"{"url":"https://i0/a.png","height":20,"width":10,"imageType":"png","original":1,"size":123.0}"#
        );
        assert_eq!(
            encode_picture("u", None, None, "jpg", None),
            r#"{"url":"u","height":null,"width":null,"imageType":"jpg","original":1,"size":null}"#
        );
        assert_eq!(encode_draw_back(42), "42");
    }

    #[test]
    fn a_string_source_is_not_a_known_share_type() {
        let body = parse_body(
            MsgKind::ShareV2,
            r#"{"source":"5","id":1,"author":"a"}"#,
            &segmenter(&[]),
        );
        let card = body.card.unwrap_or_default();
        assert_eq!(card.target.kind, MsgTargetKind::UnsupportedShare);
        assert_eq!(card.target.source.as_deref(), Some("5"));
        assert_eq!(card.subtitle.as_deref(), Some("a"));
    }

    #[test]
    fn missing_required_fields_fall_back_with_an_error() {
        let body = parse_body(MsgKind::Text, "{}", &segmenter(&[]));
        assert!(body.fallback);
        assert!(body.error.is_some());
        let body = parse_body(MsgKind::Text, "not json", &segmenter(&[]));
        assert!(body.fallback);
        let body = parse_body(MsgKind::DrawBack, "123", &segmenter(&[]));
        assert!(body.fallback);
        assert!(body.error.is_none());
    }

    /// 各调用点的卡片与基线字面量逐字一致：键序、数字转字符串、可空写
    /// `null`、动态 `thumb` 空了省键。
    #[test]
    fn encoded_share_cards_match_the_baseline_literals() {
        let video = ShareCard::Video {
            aid: 170001,
            title: "标题".into(),
            cover: "http://c/v.jpg".into(),
            author_name: "UP".into(),
            author_mid: 42,
        };
        assert_eq!(
            encode_share(&video),
            r#"{"id":"170001","title":"标题","headline":"标题","source":5,"thumb":"http://c/v.jpg","author":"UP","author_id":"42"}"#
        );

        let pgc = ShareCard::Pgc {
            ep_id: 7,
            title: "剧 第1话".into(),
            url: None,
            cover: Some("c".into()),
            type_label: im_share::pgc_type_label(1).map(str::to_owned),
        };
        assert_eq!(
            encode_share(&pgc),
            r#"{"id":"7","title":"剧 第1话","url":null,"headline":"剧 第1话","source":16,"thumb":"c","source_desc":"番剧"}"#
        );

        let Some(dyn_card) =
            ShareCard::dynamic(17, "99", None, Some("正文"), None, Some(""), None, None, 3)
        else {
            panic!("应能构造");
        };
        assert_eq!(
            encode_share(&dyn_card),
            r#"{"id":"99","title":"正文","headline":"","source":11,"author":null,"author_id":"3"}"#
        );

        let article = ShareCard::Article {
            id: "123".into(),
            headline: "专栏标题".into(),
            cover: "c".into(),
            author_name: Some("作者".into()),
            author_mid: 5,
        };
        assert_eq!(
            encode_share(&article),
            r#"{"id":"123","title":"- 哔哩哔哩专栏","headline":"专栏标题","source":6,"thumb":"c","author":"作者","author_id":"5"}"#
        );

        let live = ShareCard::Live {
            room_id: 1000,
            cover: "c".into(),
            title: "直播标题".into(),
            url: "https://live.bilibili.com/1000".into(),
            anchor_mid: 8,
            anchor_name: None,
        };
        assert_eq!(
            encode_share(&live),
            r#"{"cover":"c","sourceID":"1000","title":"直播标题","url":"https://live.bilibili.com/1000","authorID":"8","source":"直播","desc":"直播标题","author":null}"#
        );
    }

    /// 编出去的卡片，私信详情能按同一种消息类型解回来。
    #[test]
    fn encoded_share_cards_parse_back() {
        let video = ShareCard::Video {
            aid: 1,
            title: "标题".into(),
            cover: "c".into(),
            author_name: "UP".into(),
            author_mid: 2,
        };
        let body = parse_body(MsgKind::ShareV2, &encode_share(&video), &segmenter(&[]));
        assert!(body.error.is_none(), "{:?}", body.error);
        let live = ShareCard::Live {
            room_id: 1,
            cover: "c".into(),
            title: "t".into(),
            url: "u".into(),
            anchor_mid: 2,
            anchor_name: Some("主播".into()),
        };
        let body = parse_body(
            MsgKind::CommonShareCard,
            &encode_share(&live),
            &segmenter(&[]),
        );
        assert!(body.error.is_none(), "{:?}", body.error);
    }
}
