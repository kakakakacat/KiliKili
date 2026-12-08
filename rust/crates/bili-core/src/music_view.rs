//! 音乐（BGM）详情页与「使用该 BGM 的视频」列表的展示规则（#655）。
//!
//! 对应基线 `v0.1.0:lib/pages/music/view.dart`（`_buildCard` / `_buildChart` /
//! `_buildBottom`）、`controller.dart` 与 `widget/music_video_card_h.dart`。
//! 那几处界面代码里混着宿主换掉也得照做的规则，收在这里：
//!
//! - 艺人：写成「身份: 名字」，有 mid（非 0）点进空间，否则点了复制名字；
//! - 成就标签：空串不画（顺序在 `bili_api::music` 解析时已经拼好）；
//! - 「看 MV」：`mv_cid != 0` 才有；
//! - 信息三行：原唱（`origin_artist` 缺了退 `origin_artist_list`）、专辑、出处，
//!   空的不写；
//! - 三个榜单数：热度、总播放量、使用稿件量，缺了写 0（基线 `numFormat(null)`）；
//! - 评论区：`oid` 取 `music_comment.oid`，类型缺省 47；
//! - 想听：点一下翻转，计数跟着加减一；
//! - 热度曲线：按时间升序画，纵轴从最小值到最大值，横轴是 `MM-dd`；
//! - 推荐视频卡：播放 / 弹幕数、时长（≤ 0 不写）、标签用「 · 」连起来。
//!
//! 曲线怎么画（线宽、渐变色）是宿主的事，这里只给路径与刻度。

use bili_domain::music::{Artist, BgmRecommend, MusicDetail, SongHeat};

use crate::display_format;

/// 音乐评论区的缺省类型（基线 `comment.pageType ?? 47`）。
pub const DEFAULT_REPLY_TYPE: i64 = 47;

/// 曲线路径坐标系的宽与高：横轴 0 → 最早一天、[`VIEW_W`] → 最近一天；纵轴
/// 0 → 最大热度、[`VIEW_H`] → 最小热度（屏幕坐标朝下）。宿主按这个视框拉伸。
pub const VIEW_W: f64 = 1000.0;
pub const VIEW_H: f64 = 1000.0;

/// 详情卡要摆的东西（基线 `_buildCard`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicCard {
    pub title: String,
    /// 封面（也是标题栏的小图）。
    pub cover: Option<String>,
    pub artists: Vec<ArtistChip>,
    /// 「发行日期：…」；没有就不写。
    pub publish: Option<String>,
    /// 成就标签，按顺序；已去掉空串。
    pub badges: Vec<String>,
    /// 「看 MV」要打开的视频；没有 MV 时为 `None`。
    pub mv: Option<MvLink>,
    /// 原唱 / 专辑 / 出处，一行一项、`\n` 连接；可能为空串。
    pub info: String,
    /// 「热度」「总播放量」「使用稿件量」三个数，已格式化。
    pub heat: String,
    pub listen: String,
    pub relation: String,
}

/// 一位艺人。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistChip {
    /// 「身份: 名字」。
    pub label: String,
    /// 头像；空的不画。
    pub face: Option<String>,
    pub tap: ArtistTap,
}

/// 点艺人干什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtistTap {
    /// 进 UP 主空间。
    Space(i64),
    /// 没有 mid（或为 0）：复制名字。
    Copy(String),
}

/// 「看 MV」的目标（基线 `toVideoPage(bvid, cid, aid)`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MvLink {
    pub bvid: Option<String>,
    pub aid: Option<i64>,
    pub cid: i64,
}

fn non_empty(s: Option<&String>) -> Option<&str> {
    s.map(String::as_str).filter(|s| !s.is_empty())
}

fn artist_chip(a: &Artist) -> ArtistChip {
    let name = a.name.clone().unwrap_or_default();
    ArtistChip {
        label: format!("{}: {name}", a.identity.as_deref().unwrap_or_default()),
        face: a.face.clone().filter(|f| !f.is_empty()),
        tap: match a.mid {
            Some(mid) if mid != 0 => ArtistTap::Space(mid),
            _ => ArtistTap::Copy(name),
        },
    }
}

/// 原唱 / 专辑 / 出处（基线 `SelectionText` 那三行）。
///
/// 原唱是 `originArtist ?? originArtistList`：前者**存在**就用前者，哪怕是空串
/// （基线判的是 null，不是空），空串再被 `isNullOrEmpty` 滤掉。
fn info_lines(d: &MusicDetail) -> String {
    let mut lines = Vec::new();
    let origin = d.origin_artist.as_ref().or(d.origin_artist_list.as_ref());
    if let Some(o) = non_empty(origin) {
        lines.push(format!("原唱：{o}"));
    }
    if let Some(a) = non_empty(d.album.as_ref()) {
        lines.push(format!("专辑：{a}"));
    }
    if let Some(s) = non_empty(d.music_source.as_ref()) {
        lines.push(format!("出处：{s}"));
    }
    lines.join("\n")
}

/// 榜单数（基线 `NumUtils.numFormat`：`null` 写 0）。
fn rank(n: Option<i64>) -> String {
    display_format::count(n.unwrap_or(0))
}

/// 排出详情卡。
#[must_use]
pub fn card(d: &MusicDetail) -> MusicCard {
    MusicCard {
        title: d.music_title.clone().unwrap_or_default(),
        cover: d.mv_cover.clone().filter(|c| !c.is_empty()),
        artists: d.artists_list.iter().map(artist_chip).collect(),
        publish: non_empty(d.music_publish.as_ref()).map(|p| format!("发行日期：{p}")),
        badges: d
            .achievement
            .iter()
            .filter(|a| !a.is_empty())
            .cloned()
            .collect(),
        mv: (d.mv_cid != 0).then(|| MvLink {
            bvid: d.mv_bvid.clone().filter(|b| !b.is_empty()),
            aid: d.mv_aid,
            cid: d.mv_cid,
        }),
        info: info_lines(d),
        heat: rank(d.hot_song_heat.as_ref().and_then(|h| h.last_heat)),
        listen: rank(d.listen_pv),
        relation: rank(d.music_relation),
    }
}

/// 评论区（`oid`，类型）。服务端没给 `oid` 时为 `None`（基线 `comment.oid!`
/// 会直接抛错，页面停在空白；这里让宿主只是不摆评论区）。
#[must_use]
pub fn reply_target(d: &MusicDetail) -> Option<(i64, i64)> {
    let c = d.music_comment.as_ref()?;
    let oid = c.oid.filter(|o| *o != 0)?;
    Some((oid, c.page_type.unwrap_or(DEFAULT_REPLY_TYPE)))
}

/// 评论数（基线 `comment.nums ?? -1`，-1 是「不知道」）；不知道时为 `None`。
#[must_use]
pub fn reply_count(d: &MusicDetail) -> Option<i64> {
    d.music_comment
        .as_ref()
        .and_then(|c| c.nums)
        .filter(|n| *n >= 0)
}

/// 想听的初始状态与计数（基线 `wishListen ?? false`、`wishCount ?? 0`）。
#[must_use]
pub fn wish_state(d: &MusicDetail) -> (bool, i64) {
    (d.wish_listen.unwrap_or(false), d.wish_count.unwrap_or(0))
}

/// 想听写成功之后的状态与计数：翻转，计数跟着加减一（基线
/// `wishCount += hasLike ? -1 : 1`）。
#[must_use]
pub fn wish_toggled(current: bool, count: i64) -> (bool, i64) {
    (!current, if current { count - 1 } else { count + 1 })
}

/// 分享出去的链接（基线 `MusicDetailController.shareUrl`）。
#[must_use]
pub fn share_url(music_id: &str) -> String {
    format!("https://music.bilibili.com/h5/music-detail?music_id={music_id}")
}

/// 推荐列表标题栏的副标题（基线 `'共$count条视频'`）。
#[must_use]
pub fn video_count(n: usize) -> String {
    format!("共{n}条视频")
}

// ─────────────────────────── 热度曲线 ───────────────────────────

/// 热度曲线（基线 `_buildChart`）。
#[derive(Debug, Clone, PartialEq)]
pub struct HeatChart {
    /// 「近 N 日热度趋势」。
    pub heading: String,
    /// 折线的路径（SVG path 命令，坐标系见 [`VIEW_W`] / [`VIEW_H`]）。
    pub line: String,
    /// 折线下方的填充区域（闭合路径）。
    pub area: String,
    /// 纵轴刻度，从上到下：最大、中间、最小。
    pub y_labels: [String; 3],
    /// 横轴刻度：（在横轴上的位置 0–1，`MM-dd`）。
    pub x_labels: Vec<(f64, String)>,
}

/// 第 `i` 个点（共 `n` 个）在横轴上的位置，0–1。只有一个点时放中间。
#[allow(clippy::cast_precision_loss)]
fn x_frac(i: usize, n: usize) -> f64 {
    if n <= 1 {
        0.5
    } else {
        i as f64 / (n - 1) as f64
    }
}

/// 排出曲线。没有点时为 `None`（基线不画这一块）。
///
/// `max_labels` 是横轴最多写几个日期：基线把每个日期斜着写，Slint 的文字不能
/// 旋转，这里改成均匀挑几个横着写（至少两个：头尾）。
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn heat_chart(points: &[SongHeat], utc_offset: i64, max_labels: usize) -> Option<HeatChart> {
    let first = points.first()?;
    let n = points.len();
    let (min, max) = points.iter().fold((first.heat, first.heat), |(lo, hi), p| {
        (lo.min(p.heat), hi.max(p.heat))
    });
    let span = (max - min) as f64;
    let y = |heat: i64| {
        if span <= 0.0 {
            VIEW_H / 2.0
        } else {
            (max - heat) as f64 / span * VIEW_H
        }
    };
    let coords: Vec<(f64, f64)> = if n == 1 {
        // 一个点画不出线：画一条横贯的水平线。
        let y0 = y(first.heat);
        vec![(0.0, y0), (VIEW_W, y0)]
    } else {
        points
            .iter()
            .enumerate()
            .map(|(i, p)| (x_frac(i, n) * VIEW_W, y(p.heat)))
            .collect()
    };
    let line = coords
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            let cmd = if i == 0 { 'M' } else { 'L' };
            format!("{cmd} {x:.1} {y:.1}")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let last_x = coords.last().map_or(VIEW_W, |c| c.0);
    let first_x = coords.first().map_or(0.0, |c| c.0);
    let area = format!("{line} L {last_x:.1} {VIEW_H:.1} L {first_x:.1} {VIEW_H:.1} Z");

    let k = n.min(max_labels.max(2));
    let mut picks: Vec<usize> = if k <= 1 {
        vec![0]
    } else {
        (0..k).map(|j| j * (n - 1) / (k - 1)).collect()
    };
    picks.dedup();
    let x_labels = picks
        .into_iter()
        .map(|i| {
            (
                x_frac(i, n),
                display_format::month_day(points[i].date, utc_offset),
            )
        })
        .collect();
    Some(HeatChart {
        heading: format!("近{n}日热度趋势"),
        line,
        area,
        y_labels: [
            display_format::count(max),
            display_format::count(min + (max - min) / 2),
            display_format::count(min),
        ],
        x_labels,
    })
}

// ─────────────────────────── 推荐视频 ───────────────────────────

/// 「使用该 BGM 的视频」里的一张卡（基线 `MusicVideoCardH`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecommendCard {
    pub title: String,
    pub up_name: String,
    /// 播放、弹幕数；服务端没给时为空串（基线 `StatType` 跳过 null）。
    pub play: String,
    pub danmu: String,
    /// 时长；≤ 0 为空串（基线 `(duration ?? 0) > 0`）。
    pub duration: String,
    /// 标签，「 · 」连接；没有为空串。
    pub labels: String,
    pub cover: Option<String>,
    /// 点卡片打开的视频。
    pub bvid: Option<String>,
}

/// 排出一张推荐卡。
#[must_use]
pub fn recommend_card(r: &BgmRecommend) -> RecommendCard {
    RecommendCard {
        title: r.title.clone().unwrap_or_default(),
        up_name: r.up_nick_name.clone().unwrap_or_default(),
        play: r.play.map(display_format::count).unwrap_or_default(),
        danmu: r.danmu.map(display_format::count).unwrap_or_default(),
        duration: r
            .duration
            .filter(|d| *d > 0)
            .map(display_format::duration)
            .unwrap_or_default(),
        labels: r.labels.join(" · "),
        cover: r.cover.clone().filter(|c| !c.is_empty()),
        bvid: r.bvid.clone().filter(|b| !b.is_empty()),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use bili_domain::music::{HotSongHeat, MusicComment};

    const CST: i64 = 8 * 3600;

    fn artist(mid: Option<i64>, name: &str, identity: &str) -> Artist {
        Artist {
            mid,
            name: Some(name.to_owned()),
            face: Some(String::new()),
            identity: Some(identity.to_owned()),
        }
    }

    #[test]
    fn artists_open_space_or_copy_name() {
        let d = MusicDetail {
            artists_list: vec![
                artist(Some(42), "甲", "演唱"),
                artist(Some(0), "乙", "作曲"),
                artist(None, "丙", "作词"),
            ],
            ..MusicDetail::default()
        };
        let c = card(&d);
        assert_eq!(c.artists[0].label, "演唱: 甲");
        assert_eq!(c.artists[0].tap, ArtistTap::Space(42));
        assert_eq!(
            c.artists[1].tap,
            ArtistTap::Copy("乙".to_owned()),
            "mid 0 复制"
        );
        assert_eq!(c.artists[2].tap, ArtistTap::Copy("丙".to_owned()));
        assert_eq!(c.artists[0].face, None, "空头像不画");
    }

    #[test]
    fn info_prefers_origin_artist_and_skips_empty() {
        let d = MusicDetail {
            origin_artist: Some("原唱甲".to_owned()),
            origin_artist_list: Some("列表".to_owned()),
            album: Some(String::new()),
            music_source: Some("某番".to_owned()),
            ..MusicDetail::default()
        };
        assert_eq!(card(&d).info, "原唱：原唱甲\n出处：某番");
        let d = MusicDetail {
            origin_artist_list: Some("列表".to_owned()),
            ..MusicDetail::default()
        };
        assert_eq!(card(&d).info, "原唱：列表", "缺 origin_artist 退到列表");
        let d = MusicDetail {
            origin_artist: Some(String::new()),
            origin_artist_list: Some("列表".to_owned()),
            ..MusicDetail::default()
        };
        assert_eq!(card(&d).info, "", "空串也算存在（基线 `??` 只判 null）");
    }

    #[test]
    fn mv_badges_and_ranks() {
        let d = MusicDetail {
            mv_cid: 0,
            achievement: vec!["热歌榜第 1".to_owned(), String::new()],
            listen_pv: Some(123_456),
            hot_song_heat: Some(HotSongHeat {
                last_heat: Some(9),
                song_heat: Vec::new(),
            }),
            ..MusicDetail::default()
        };
        let c = card(&d);
        assert_eq!(c.mv, None, "mv_cid 为 0 不画「看 MV」");
        assert_eq!(c.badges, ["热歌榜第 1"]);
        assert_eq!(c.heat, "9");
        assert_eq!(c.listen, "12.3万");
        assert_eq!(c.relation, "0", "缺了写 0");
        let d = MusicDetail {
            mv_cid: 7,
            mv_bvid: Some("BV1".to_owned()),
            music_publish: Some("2024-01-01".to_owned()),
            ..MusicDetail::default()
        };
        let c = card(&d);
        assert_eq!(c.mv.expect("有 MV").cid, 7);
        assert_eq!(c.publish.as_deref(), Some("发行日期：2024-01-01"));
    }

    #[test]
    fn reply_target_defaults_type_47() {
        let mut d = MusicDetail {
            music_comment: Some(MusicComment {
                nums: Some(-1),
                oid: Some(99),
                page_type: None,
            }),
            ..MusicDetail::default()
        };
        assert_eq!(reply_target(&d), Some((99, 47)));
        assert_eq!(reply_count(&d), None, "-1 是不知道");
        d.music_comment = None;
        assert_eq!(reply_target(&d), None);
    }

    #[test]
    fn wish_toggles_and_counts() {
        assert_eq!(wish_toggled(false, 3), (true, 4));
        assert_eq!(wish_toggled(true, 3), (false, 2));
        assert_eq!(wish_state(&MusicDetail::default()), (false, 0));
    }

    #[test]
    fn chart_spans_min_to_max_in_time_order() {
        // 2026-11-26/27/28 00:00 +08:00
        let day0 = 1_795_795_200 - 2 * 86_400;
        let pts: Vec<SongHeat> = [10, 30, 20]
            .iter()
            .enumerate()
            .map(|(i, h)| SongHeat {
                date: day0 + i64::try_from(i).expect("小") * 86_400,
                heat: *h,
            })
            .collect();
        let c = heat_chart(&pts, CST, 7).expect("有点");
        assert_eq!(c.heading, "近3日热度趋势");
        assert_eq!(c.line, "M 0.0 1000.0 L 500.0 0.0 L 1000.0 500.0");
        assert!(c.area.ends_with("L 1000.0 1000.0 L 0.0 1000.0 Z"));
        assert_eq!(c.y_labels, ["30", "20", "10"].map(str::to_owned));
        assert_eq!(
            c.x_labels
                .iter()
                .map(|(_, d)| d.as_str())
                .collect::<Vec<_>>(),
            ["11-26", "11-27", "11-28"]
        );
    }

    #[test]
    fn chart_picks_evenly_spaced_dates() {
        let pts: Vec<SongHeat> = (0..30)
            .map(|i| SongHeat {
                date: 1_795_795_200 + i * 86_400,
                heat: 5,
            })
            .collect();
        let c = heat_chart(&pts, CST, 4).expect("有点");
        let at: Vec<f64> = c.x_labels.iter().map(|(x, _)| *x).collect();
        assert_eq!(at.len(), 4);
        assert!((at[0] - 0.0).abs() < 1e-9 && (at[3] - 1.0).abs() < 1e-9);
        assert!(c.line.starts_with("M 0.0 500.0"), "持平画在中间");
        assert!(heat_chart(&[], CST, 4).is_none());
    }

    #[test]
    fn recommend_card_formats_like_the_baseline() {
        let r = BgmRecommend {
            title: Some("标题".to_owned()),
            play: Some(12_000),
            danmu: None,
            duration: Some(0),
            labels: vec!["鬼畜".to_owned(), "音MAD".to_owned()],
            ..BgmRecommend::default()
        };
        let c = recommend_card(&r);
        assert_eq!(c.play, "1.2万");
        assert_eq!(c.danmu, "");
        assert_eq!(c.duration, "", "0 秒不写");
        assert_eq!(c.labels, "鬼畜 · 音MAD");
        assert_eq!(video_count(3), "共3条视频");
        assert_eq!(
            share_url("MA1"),
            "https://music.bilibili.com/h5/music-detail?music_id=MA1"
        );
    }
}
