//! 赛事卡的展示规则（#656）：比赛详情页与综合搜索的赛事卡共用。
//!
//! 对应基线 `v0.1.0:lib/pages/match_info/widgets/match_info_item.dart` 的
//! `buildContestItem` / `buildMatchBtn` / `buildTeamInfo`。那几个函数里混着
//! 几条宿主换掉也得照做的规则，收在这里：
//!
//! - 赛段后面跟什么时间：已结束（3）跟相对日期 + 「已结束」，未开始（1）且有
//!   开赛时间跟 `yy-MM-dd HH:mm`，进行中（2）什么也不跟；
//! - 比分位：未开始写「VS」，其余写「主 : 客」（缺的按 0）；
//! - 按钮：进行中只有「观看直播」；否则有直播间号给「直播间」、有回放地址给
//!   「回放」，两个都有时回放在前（房间号 0 当没有，与基线不同，见 `buttons`）；
//! - 队徽：优先完整版 `logoFull`，没有时拿 `logo` 拼上图床域名。
//!
//! 按钮上的字、按钮样式（进行中那个是实心的）是宿主的事，这里只给种类。

use bili_domain::match_info::{MatchContest, MatchTeam};

use crate::display_format;

/// 比赛状态：未开始（基线 `contestStatus == 1`）。
const STATUS_UPCOMING: i64 = 1;
/// 比赛状态：进行中。
const STATUS_LIVE: i64 = 2;
/// 比赛状态：已结束。
const STATUS_FINISHED: i64 = 3;

/// 队徽只给相对路径时补的图床域名（基线 `'https://i1.hdslb.com${team.logo}'`）。
const LOGO_HOST: &str = "https://i1.hdslb.com";

/// 一张赛事卡要摆的东西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchCard {
    /// 赛事名（第一行粗体），没有就不画这一行。
    pub season: Option<String>,
    /// 第二行：赛段与时间，如「决赛    26-11-28 12:00」。可能为空串。
    pub info: String,
    /// 两队中间的大字：「VS」或「2 : 1」。
    pub score: String,
    pub home: TeamCard,
    pub away: TeamCard,
    /// 底部按钮，按从左到右的顺序。
    pub buttons: Vec<MatchButton>,
}

/// 一支队伍。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamCard {
    pub title: Option<String>,
    /// 队徽地址（已补全）。
    pub logo: String,
}

/// 底部按钮。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchButton {
    /// 进行中的「观看直播」（实心按钮），进直播间。
    WatchLive { room: i64 },
    /// 「直播间」，进直播间。
    LiveRoom { room: i64 },
    /// 「回放」，按链接路由打开。
    Playback { url: String },
}

/// 把一场比赛排成卡片。`now` 与 `utc_offset_secs` 给已结束那条的相对日期用
/// （同 [`display_format::relative_date`]）。
///
/// 两队缺任何一支时返回 `None`：基线在这里对 `homeTeam!` 强解，缺了整张卡
/// 画不出来，详情页外面包了 `try` 退成空白。
#[must_use]
pub fn card(contest: &MatchContest, now: i64, utc_offset_secs: i64) -> Option<MatchCard> {
    let home = team(contest.home_team.as_ref()?);
    let away = team(contest.away_team.as_ref()?);
    Some(MatchCard {
        season: contest.season.as_ref().and_then(|s| s.title.clone()),
        info: info(contest, now, utc_offset_secs),
        score: score(contest),
        home,
        away,
        buttons: buttons(contest),
    })
}

fn team(t: &MatchTeam) -> TeamCard {
    TeamCard {
        title: t.title.clone(),
        // 基线 `team.logoFull ?? …`：只看是否为 null，空串照用。两个都没有时
        // 基线拼出 `…/null`，这里给空串（一样是画不出图）。
        logo: t
            .logo_full
            .clone()
            .or_else(|| t.logo.as_ref().map(|l| format!("{LOGO_HOST}{l}")))
            .unwrap_or_default(),
    }
}

fn info(c: &MatchContest, now: i64, utc_offset_secs: i64) -> String {
    let mut out = c.game_stage.clone().unwrap_or_default();
    match c.contest_status {
        Some(STATUS_FINISHED) => {
            let date = display_format::relative_date(c.stime.unwrap_or(0), now, utc_offset_secs);
            out.push_str("    ");
            out.push_str(&date);
            out.push_str(" 已结束");
        }
        Some(STATUS_UPCOMING) => {
            if let Some(stime) = c.stime {
                out.push_str("    ");
                out.push_str(&display_format::short_year_date_time(
                    stime,
                    utc_offset_secs,
                ));
            }
        }
        _ => {}
    }
    out
}

fn score(c: &MatchContest) -> String {
    if c.contest_status == Some(STATUS_UPCOMING) {
        "VS".to_owned()
    } else {
        format!(
            "{} : {}",
            c.home_score.unwrap_or(0),
            c.away_score.unwrap_or(0)
        )
    }
}

fn buttons(c: &MatchContest) -> Vec<MatchButton> {
    // 直播间号 0 表示没有直播（见 `MatchContest::live_room`）。基线只判
    // `liveRoom != null`，0 也给按钮、点了进一个空房间；这里不给。
    let room = c.live_room.filter(|r| *r > 0);
    if c.contest_status == Some(STATUS_LIVE) {
        // 基线进行中只看这一个按钮，没有房间号时它点了什么也不做（`toLiveRoom(null)`），
        // 这里干脆不画。
        return room
            .map(|room| vec![MatchButton::WatchLive { room }])
            .unwrap_or_default();
    }
    let mut out = Vec::new();
    if let Some(url) = c.playback.as_ref().filter(|u| !u.is_empty()) {
        out.push(MatchButton::Playback { url: url.clone() });
    }
    if let Some(room) = room {
        out.push(MatchButton::LiveRoom { room });
    }
    out
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use bili_domain::match_info::MatchSeason;

    use super::*;

    // 2026-11-28 12:00:00 +08:00
    const NOW: i64 = 1_795_838_400;
    const CST: i64 = 8 * 3600;

    fn contest(status: i64) -> MatchContest {
        MatchContest {
            id: Some(1),
            game_stage: Some("决赛".into()),
            stime: Some(NOW + 3600),
            home_score: Some(2),
            away_score: None,
            live_room: Some(100),
            season: Some(MatchSeason {
                title: Some("S15".into()),
                logo: None,
            }),
            home_team: Some(MatchTeam {
                title: Some("A".into()),
                logo: Some("/a.png".into()),
                logo_full: None,
            }),
            away_team: Some(MatchTeam {
                title: None,
                logo: None,
                logo_full: Some("https://x/b.png".into()),
            }),
            contest_status: Some(status),
            playback: Some("https://www.bilibili.com/video/BV1xx".into()),
        }
    }

    #[test]
    fn upcoming_shows_vs_and_start_time() {
        let c = card(&contest(1), NOW, CST).expect("card");
        assert_eq!(c.season.as_deref(), Some("S15"));
        assert_eq!(c.info, "决赛    26-11-28 13:00");
        assert_eq!(c.score, "VS");
        assert_eq!(c.home.logo, "https://i1.hdslb.com/a.png");
        assert_eq!(c.away.logo, "https://x/b.png");
        // 回放在前、直播间在后。
        assert_eq!(
            c.buttons,
            vec![
                MatchButton::Playback {
                    url: "https://www.bilibili.com/video/BV1xx".into()
                },
                MatchButton::LiveRoom { room: 100 },
            ]
        );
    }

    #[test]
    fn upcoming_without_time_shows_stage_only() {
        let mut c = contest(1);
        c.stime = None;
        assert_eq!(card(&c, NOW, CST).expect("card").info, "决赛");
    }

    #[test]
    fn live_only_offers_watch_live() {
        let c = card(&contest(2), NOW, CST).expect("card");
        assert_eq!(c.info, "决赛");
        assert_eq!(c.score, "2 : 0");
        assert_eq!(c.buttons, vec![MatchButton::WatchLive { room: 100 }]);
    }

    #[test]
    fn finished_shows_relative_date() {
        let mut c = contest(3);
        c.stime = Some(NOW - 2 * 3600);
        c.live_room = Some(0);
        c.playback = Some(String::new());
        c.game_stage = None;
        let c = card(&c, NOW, CST).expect("card");
        assert_eq!(c.info, "    2小时前 已结束");
        assert!(c.buttons.is_empty());
    }

    #[test]
    fn missing_team_gives_no_card() {
        let mut c = contest(1);
        c.away_team = None;
        assert!(card(&c, NOW, CST).is_none());
    }
}
