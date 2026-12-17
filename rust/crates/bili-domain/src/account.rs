//! 账号模型与「哪个请求用哪个账号」（#406，EPIC #350 模块 4 第一步）。
//!
//! 基线把这件事拆在五个文件里：账号与 mid / csrf / 账号头的推导
//! （`v0.1.0:lib/utils/accounts/account.dart`）、四个账号槽位与 `history` 回退
//! （`v0.1.0:lib/utils/accounts.dart`）、按接口路径选槽位的 `ApiType.apiTypeSet`
//! （`api_type.dart`）、Cookie 串拼装与未登录拒发心跳（`account_mgr.dart`）、
//! Cookie 登录的片段过滤（`pages/login/controller.dart` 的 `validateCookie`）。
//! 这些都是「协议没规定、但换宿主也不该重写」的决定，所以整体搬到这里；
//! 宿主只负责把凭据存下来、把选出来的账号挂到请求上。
//!
//! **本模块不碰存储**：凭据怎么落盘在 `bili-store`（#407，ADR-005）。这里的 [`Account`] 只是
//! 内存里的值，[`AccountSlots`] 只记每个槽位指向哪个 mid。
//!
//! 「接口 → 槽位」表 [`request_account`] 用的是基线 `Api.*` 常量的**原值**
//! （有的是相对路径、有的带 host、有一条还带查询串），因为基线的
//! 拦截器拿来比对的就是这个原值。现在没有那个拦截器，由调用方按这张表
//! 选好账号再把凭据传进来。

use std::collections::BTreeSet;

use crate::login::LoginTokens;
use crate::redact::Redacted;

/// 账号槽位。顺序即基线 `AccountType.values` 的顺序，存储里记的是下标，
/// **不能调换**。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccountType {
    /// 主账号：没有在表里列出的接口都用它。
    Main,
    /// 记录观看：心跳、播放记录，以及会写进记录或依赖进度的详情接口。
    Heartbeat,
    /// 推荐：首页推荐、热门、排行、搜索等「结果因人而异」的列表。
    Recommend,
    /// 视频取流。
    Video,
}

impl AccountType {
    /// 全部槽位，按存储下标排列。
    pub const ALL: [Self; 4] = [Self::Main, Self::Heartbeat, Self::Recommend, Self::Video];

    /// 存储下标（基线 `AccountType.index`）。
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// 由存储下标还原；越界返回 `None`（基线 `AccountType.values[i]` 会抛）。
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// 走这个槽位的接口。`Main` 是兜底，没有专门的表。
    #[must_use]
    pub const fn paths(self) -> &'static [&'static str] {
        match self {
            Self::Main => &[],
            Self::Heartbeat => HEARTBEAT_PATHS,
            Self::Recommend => RECOMMEND_PATHS,
            Self::Video => VIDEO_PATHS,
        }
    }
}

/// 一个请求该用哪个账号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestAccount {
    /// 固定用未登录身份：登录流程本身（基线 `ApiType.loginApi`）。
    Anonymous,
    /// 用该槽位当前指向的账号（槽位可能指向未登录身份）。
    Slot(AccountType),
}

/// 登录流程的接口：无论槽位怎么分配，一律以未登录身份发出。
/// 基线 `ApiType.loginApi`。
pub const LOGIN_PATHS: &[&str] = &[
    "https://passport.bilibili.com/x/passport-tv-login/qrcode/auth_code",
    "https://passport.bilibili.com/x/passport-tv-login/qrcode/poll",
    "https://passport.bilibili.com/x/passport-login/captcha?source=main_web",
    "https://passport.bilibili.com/x/passport-login/web/key",
    "https://passport.bilibili.com/x/passport-login/sms/send",
    "https://passport.bilibili.com/x/passport-login/oauth2/login",
    "https://passport.bilibili.com/x/passport-login/login/sms",
    "https://passport.bilibili.com/x/safecenter/user/info",
    "https://passport.bilibili.com/x/safecenter/captcha/pre",
    "https://passport.bilibili.com/x/safecenter/common/sms/send",
    "https://passport.bilibili.com/x/safecenter/login/tel/verify",
    "https://passport.bilibili.com/x/passport-login/oauth2/access_token",
];

/// 播放心跳。未登录时基线直接拒发（见 [`rejects_anonymous`]）。
pub const HEARTBEAT_PATH: &str = "/x/click-interface/web/heartbeat";

/// 「记录观看」槽位的接口。基线 `apiTypeSet[AccountType.heartbeat]`。
///
/// 基线表里注释掉的那些（历史列表、空间页、专栏……）刻意不列：它们走主账号。
pub const HEARTBEAT_PATHS: &[&str] = &[
    "/x/web-interface/wbi/view",
    "/x/v2/reply",
    "/x/v2/reply/reply",
    // 观看记录
    HEARTBEAT_PATH,
    "/x/v2/history/report",
    "https://api.live.bilibili.com/xlive/web-room/v1/index/roomEntryAction",
    "https://api.live.bilibili.com/xlive/app-ucenter/v1/like_info_v3/like/likeReportV3",
    "/x/v1/medialist/history",
    // 直播观看心跳（#1005，上游 `bd93f4792` 的 `// live trace`）
    "https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/E",
    "https://live-trace.bilibili.com/xlive/data-interface/v1/x25Kn/X",
    // 进度
    "/pgc/view/web/season",
    "/pugv/view/web/season",
    "/x/player/pagelist",
    "https://api.live.bilibili.com/xlive/web-room/v2/index/getRoomPlayInfo",
    "https://api.live.bilibili.com/xlive/web-room/v1/index/getH5InfoByRoom",
    "/x/player/online/total",
    "/x/polymer/web-dynamic/v1/detail",
    "/x/web-interface/view/conclusion/get",
    "/x/polymer/web-space/seasons_archives_list",
    "/x/series/archives",
    "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo",
    "https://api.live.bilibili.com/xlive/web-room/v1/dM/gethistory",
    "https://api.live.bilibili.com/av/v1/SuperChat/getMessageList",
    "https://api.live.bilibili.com/xlive/web-room/v1/index/getInfoByUser",
];

/// 「推荐」槽位的接口。基线 `apiTypeSet[AccountType.recommend]`。
pub const RECOMMEND_PATHS: &[&str] = &[
    "/x/web-interface/wbi/index/top/feed/rcmd",
    "https://app.bilibili.com/x/v2/feed/index",
    "https://app.bilibili.com/x/feed/dislike",
    "https://app.bilibili.com/x/feed/dislike/cancel",
    "/x/web-interface/popular",
    "/x/web-interface/archive/related",
    "https://api.live.bilibili.com/xlive/web-interface/v1/second/getUserRecommend",
    "/x/v2/search/trending/ranking",
    "https://app.bilibili.com/x/v2/search/recommend",
    "/x/web-interface/ranking/v2",
    "/pgc/web/rank/list",
    "/pgc/season/rank/web/list",
    "/pgc/season/index/result",
    "/x/web-interface/popular/series/one",
    "/x/web-interface/popular/series/list",
    "/x/web-interface/popular/precious",
    "https://api.live.bilibili.com/xlive/app-interface/v2/index/getAreaList",
    "https://api.live.bilibili.com/xlive/app-interface/v2/index/feed",
    "https://api.live.bilibili.com/xlive/app-interface/v2/second/getList",
    "https://api.live.bilibili.com/room/v1/Area/getList",
    "/x/copyright-music-publicity/bgm/recommend_list",
    "/x/topic/web/dynamic/rcmd",
    "/x/polymer/web-dynamic/v1/feed/topic",
    "https://app.bilibili.com/x/topic/web/details/top",
    "https://api.live.bilibili.com/xlive/app-interface/v2/index/feedback",
    // 不同账号搜索结果可能不一样
    "https://s.search.bilibili.com/main/hotword",
    "/x/web-interface/wbi/search/default",
    "/x/web-interface/suggest",
    "/x/web-interface/wbi/search/type",
    "/x/web-interface/wbi/search/all/v2",
    "/x/polymer/web-dynamic/v1/feed/space/search",
    "/x/space/wbi/arc/search",
    "https://api.live.bilibili.com/xlive/app-interface/v2/search_live",
];

/// 「视频取流」槽位的接口。基线 `apiTypeSet[AccountType.video]`。
pub const VIDEO_PATHS: &[&str] = &[
    "/x/player/wbi/playurl",
    "/pgc/player/web/v2/playurl",
    "/pugv/player/web/playurl",
    "/ogv/player/playview",
    "/x/tv/playurl",
    "/x/player/videoshot",
];

/// 给定接口（基线 `Api.*` 原值）该用哪个账号。
///
/// 判定顺序与基线 `AccountManager._findAccount` 相同：登录接口优先，再按
/// [`AccountType::ALL`] 的顺序取第一个命中的槽位，都不中就是主账号。
/// 整串精确比对，不做前缀或去查询串的归一——基线就是 `Set.contains`。
#[must_use]
pub fn request_account(path: &str) -> RequestAccount {
    if LOGIN_PATHS.contains(&path) {
        return RequestAccount::Anonymous;
    }
    let slot = AccountType::ALL
        .into_iter()
        .find(|t| t.paths().contains(&path))
        .unwrap_or(AccountType::Main);
    RequestAccount::Slot(slot)
}

/// 选到的账号未登录时，这个请求是否应直接不发。
///
/// 只有播放心跳：未登录发心跳没有意义，还会被服务端记成匿名播放。
#[must_use]
pub fn rejects_anonymous(path: &str) -> bool {
    path == HEARTBEAT_PATH
}

/// 每个账号（含未登录）都带的请求头。基线 `Constants.baseHeaders`。
pub const BASE_HEADERS: [(&str, &str); 3] = [
    ("env", "prod"),
    ("app-key", "android64"),
    ("x-bili-aurora-zone", "sh001"),
];

/// `x-bili-aurora-eid`：mid 的十进制 ASCII 逐字节异或固定键，再做去掉填充
/// 的标准 base64。mid 为 0（未登录）时为空串。基线 `IdUtils.genAuroraEid`。
#[must_use]
pub fn aurora_eid(mid: i64) -> String {
    const KEY: &[u8] = b"ad1va46a7lza";
    if mid == 0 {
        return String::new();
    }
    let bytes: Vec<u8> = mid
        .to_string()
        .bytes()
        .zip(KEY.iter().cycle())
        .map(|(b, k)| b ^ k)
        .collect();
    base64_no_pad(&bytes)
}

fn base64_no_pad(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << (16 - 8 * i)));
        // 3 字节出 4 个字符，不足 3 字节时只出 len + 1 个（即去掉 `=` 后的样子）。
        for i in 0..=chunk.len() {
            let idx = (n >> (18 - 6 * i)) & 0x3f;
            out.push(char::from(ALPHABET[idx as usize]));
        }
    }
    out
}

/// 未登录身份的请求头。
#[must_use]
pub fn anonymous_headers() -> Vec<(String, String)> {
    BASE_HEADERS
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// 已登录账号的请求头：基础头 + `x-bili-mid` + `x-bili-aurora-eid`。
///
/// `x-bili-mid` 用 cookie 里的原串（`mid_str`），aurora-eid 用解析后的数——
/// 基线就是这样分开取的，两者只在 cookie 带前导零时才会不同。
#[must_use]
pub fn login_headers(mid_str: &str, mid: i64) -> Vec<(String, String)> {
    let mut headers = anonymous_headers();
    headers.push(("x-bili-mid".to_owned(), mid_str.to_owned()));
    headers.push(("x-bili-aurora-eid".to_owned(), aurora_eid(mid)));
    headers
}

/// 由 bilibili 域的 cookie 推导出的身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountIdentity {
    pub mid: i64,
    /// `DedeUserID` 原串，也是基线本地存储里账号的主键。
    pub mid_str: String,
    /// `bili_jct`。缺它时基线在**用到 csrf 时**才抛，所以这里单独可空。
    pub csrf: Option<Redacted<String>>,
    pub headers: Vec<(String, String)>,
}

/// 从 cookie 推导身份；没有 `DedeUserID` 或它不是整数时返回 `None`
/// （基线在第一次访问 `mid` 时抛异常）。
///
/// `DedeUserID` 按基线 `int.parse` 的常见形态解析（允许首尾空白与正负号）；
/// 基线还认 `0x` 前缀的十六进制，cookie 里不会出现，刻意没跟。
#[must_use]
pub fn identity_from_cookies<'a, I>(cookies: I) -> Option<AccountIdentity>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    let mut mid_str = None;
    let mut csrf = None;
    for (name, value) in cookies {
        match name {
            "DedeUserID" => mid_str = Some(value),
            "bili_jct" => csrf = Some(value),
            _ => {}
        }
    }
    let mid_str = mid_str?;
    let mid = mid_str.trim().parse::<i64>().ok()?;
    Some(AccountIdentity {
        mid,
        mid_str: mid_str.to_owned(),
        csrf: csrf.map(|c| Redacted::new(c.to_owned())),
        headers: login_headers(mid_str, mid),
    })
}

/// 一个已登录账号（内存里的值，不含存储）。
///
/// cookie 只存 bilibili 根域、`/` 路径下的那一组 name → value，和基线
/// `BiliCookieJar.toJson` 导出的形状一致；顺序保留，便于原样导回。
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    cookies: Vec<(String, Redacted<String>)>,
    pub access_key: Option<Redacted<String>>,
    pub refresh: Option<Redacted<String>>,
    /// App 端的设备标识。登录账号各自一份，缺省时由宿主沿用未登录身份的。
    pub buvid: Option<String>,
    /// 这个账号当前占着哪些槽位。与 [`AccountSlots`] 一起由
    /// [`AccountSlots::set`] 维护，存储里要一并保存。
    pub types: BTreeSet<AccountType>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 不打 cookie 名：见 `LoginCookie` 的 Debug。mid 不是凭据，排查要用。
        f.debug_struct("Account")
            .field("mid", &self.mid())
            .field("cookies", &self.cookies.len())
            .field("types", &self.types)
            .finish_non_exhaustive()
    }
}

impl Account {
    /// 用一组 cookie 建账号。同名 cookie 后者覆盖前者、位置不变（基线是 Map）。
    #[must_use]
    pub fn new<I>(
        cookies: I,
        access_key: Option<String>,
        refresh: Option<String>,
        types: BTreeSet<AccountType>,
        buvid: Option<String>,
    ) -> Self
    where
        I: IntoIterator<Item = (String, String)>,
    {
        let mut account = Self {
            cookies: Vec::new(),
            access_key: access_key.map(Redacted::new),
            refresh: refresh.map(Redacted::new),
            buvid,
            types,
        };
        for (name, value) in cookies {
            account.set_cookie(name, value);
        }
        account
    }

    /// 登录接口交回的身份材料 → 账号（基线 `LoginPageController.setAccount`
    /// 的前半段）。新账号不占任何槽位，由 [`AccountSlots::upsert_login`] 处理。
    #[must_use]
    pub fn from_login_tokens(tokens: LoginTokens) -> Self {
        Self::new(
            tokens
                .cookies
                .into_iter()
                .map(|c| (c.name, c.value.into_inner())),
            Some(tokens.access_token.into_inner()),
            Some(tokens.refresh_token.into_inner()),
            BTreeSet::new(),
            None,
        )
    }

    /// 写入或覆盖一个 cookie。
    pub fn set_cookie(&mut self, name: String, value: String) {
        match self.cookies.iter_mut().find(|(n, _)| *n == name) {
            Some((_, v)) => *v = Redacted::new(value),
            None => self.cookies.push((name, Redacted::new(value))),
        }
    }

    /// 没有 `buvid3` 时补一个（基线 `BiliCookieJar.setBuvid3`）。生成方式
    /// 带随机数，由调用方给。
    pub fn ensure_buvid3(&mut self, generate: impl FnOnce() -> String) {
        if self.cookie("buvid3").is_none() {
            self.cookies
                .push(("buvid3".to_owned(), Redacted::new(generate())));
        }
    }

    #[must_use]
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.expose().as_str())
    }

    /// 全部 cookie（name, value），按写入顺序。**取出的是凭据。**
    pub fn cookies(&self) -> impl Iterator<Item = (&str, &str)> {
        self.cookies
            .iter()
            .map(|(n, v)| (n.as_str(), v.expose().as_str()))
    }

    #[must_use]
    pub fn identity(&self) -> Option<AccountIdentity> {
        identity_from_cookies(self.cookies())
    }

    /// mid；cookie 不完整时为 `None`。
    #[must_use]
    pub fn mid(&self) -> Option<i64> {
        self.identity().map(|i| i.mid)
    }
}

/// 四个槽位各指向哪个账号：`Some(mid)` 是已登录账号，`None` 是未登录身份。
/// 基线 `Accounts.accountMode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccountSlots {
    slots: [Option<i64>; 4],
}

/// [`AccountSlots::set`] 等操作之后宿主要做的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlotChange {
    /// 主账号由已登录变为未登录：宿主要走登出主账号的收尾。
    pub main_logged_out: bool,
    /// 主账号由未登录变为已登录，或换了一个已登录账号。
    pub main_logged_in: bool,
}

impl AccountSlots {
    /// 按账号身上记的槽位还原（基线 `Accounts.refresh`）。同一槽位被多个
    /// 账号认领时后者胜，与基线遍历存储的顺序一致。
    #[must_use]
    pub fn from_accounts(accounts: &[Account]) -> Self {
        let mut slots = Self::default();
        for account in accounts {
            let Some(mid) = account.mid() else { continue };
            for t in &account.types {
                slots.slots[t.index()] = Some(mid);
            }
        }
        slots
    }

    #[must_use]
    pub const fn get(&self, t: AccountType) -> Option<i64> {
        self.slots[t.index()]
    }

    /// 写观看记录用哪个槽位：「记录观看」未登录时回退到主账号。
    /// 基线 `Accounts.history`。
    #[must_use]
    pub const fn history_type(heartbeat_is_login: bool) -> AccountType {
        if heartbeat_is_login {
            AccountType::Heartbeat
        } else {
            AccountType::Main
        }
    }

    /// 写观看记录用的账号。
    #[must_use]
    pub const fn history(&self) -> Option<i64> {
        self.get(Self::history_type(
            self.get(AccountType::Heartbeat).is_some(),
        ))
    }

    /// 无痕模式是否开着：有账号、而「记录观看」槽位指向未登录身份。
    /// 基线 `MineController.anonymity` 的初值
    /// （`Accounts.account.isNotEmpty && !Accounts.heartbeat.isLogin`）。
    #[must_use]
    pub const fn incognito(&self, has_accounts: bool) -> bool {
        has_accounts && self.get(AccountType::Heartbeat).is_none()
    }

    /// 槽位 `t` 临时当作未登录，不动账号身上记的槽位（所以不落盘）。
    /// 「仅本次」无痕模式用它：基线只改内存里的
    /// `Accounts.accountMode[heartbeat]`，重启后回到存下的分配（#421）。
    #[must_use]
    pub const fn with_anonymous(mut self, t: AccountType) -> Self {
        self.slots[t.index()] = None;
        self
    }

    /// 某个请求该用的账号。
    #[must_use]
    pub fn for_request(&self, path: &str) -> Option<i64> {
        match request_account(path) {
            RequestAccount::Anonymous => None,
            RequestAccount::Slot(t) => self.get(t),
        }
    }

    /// 把槽位 `t` 指向 `mid`（`None` = 未登录），并把 `t` 从旧账号的
    /// `types` 挪到新账号上。基线 `Accounts.set`。
    pub fn set(
        &mut self,
        accounts: &mut [Account],
        t: AccountType,
        mid: Option<i64>,
    ) -> SlotChange {
        let old = self.slots[t.index()];
        for account in accounts.iter_mut() {
            let account_mid = account.mid();
            if account_mid.is_some() && account_mid == old {
                account.types.remove(&t);
            }
        }
        for account in accounts.iter_mut() {
            let account_mid = account.mid();
            if account_mid.is_some() && account_mid == mid {
                account.types.insert(t);
            }
        }
        self.slots[t.index()] = mid;
        if t == AccountType::Main {
            SlotChange {
                main_logged_out: mid.is_none(),
                main_logged_in: mid.is_some(),
            }
        } else {
            SlotChange::default()
        }
    }

    /// 刚登录的账号并进账号列表（基线 `setAccount` 的后半段）：同 mid 的旧账号
    /// 被替换，原本指向它的槽位继续指向它。
    ///
    /// 与基线有一处刻意不同：新账号**继承**旧账号的 `types`。基线新建的
    /// `LoginAccount` 槽位集合为空，内存里的槽位虽然还指着它，落盘的
    /// 却丢了槽位，下次启动 `refresh` 后那几个槽位就变回未登录。这里按「槽位
    /// 不变」把它补齐，否则持久化（#407）后会复现同样的丢失。
    ///
    /// 返回新账号在列表里的下标；cookie 不完整（推不出 mid）时不并入，返回 `None`。
    pub fn upsert_login(&self, accounts: &mut Vec<Account>, mut account: Account) -> Option<usize> {
        let mid = account.mid()?;
        for t in AccountType::ALL {
            if self.get(t) == Some(mid) {
                account.types.insert(t);
            }
        }
        if let Some(i) = accounts.iter().position(|a| a.mid() == Some(mid)) {
            accounts[i] = account;
            Some(i)
        } else {
            accounts.push(account);
            Some(accounts.len() - 1)
        }
    }

    /// 删掉若干账号：指向它们的槽位回到未登录（基线 `Accounts.deleteAll`）。
    pub fn remove(&mut self, accounts: &mut Vec<Account>, mids: &[i64]) -> SlotChange {
        let main_was_login = self.get(AccountType::Main).is_some();
        for slot in &mut self.slots {
            if slot.is_some_and(|m| mids.contains(&m)) {
                *slot = None;
            }
        }
        accounts.retain(|a| a.mid().is_none_or(|m| !mids.contains(&m)));
        SlotChange {
            main_logged_out: main_was_login && self.get(AccountType::Main).is_none(),
            main_logged_in: false,
        }
    }
}

/// 拼 `Cookie` 请求头用的一条 cookie。`path` 为空表示没有 Path 属性
/// （调用方事先写在请求头里的那些）。
#[derive(Debug, Clone, Copy)]
pub struct CookiePart<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub path: Option<&'a str>,
}

/// 拼 `Cookie` 请求头：无 Path 的排最前，其余按 Path 长度降序，长度相同保持
/// 原顺序；`name=value` 以 `"; "` 连接。基线 `AccountManager.getCookies`。
///
/// Path 长度按 UTF-16 码元数算，与基线 `String.length` 一致。基线用的
/// `List.sort` 在 32 条以内是稳定的插入排序，这里用稳定排序对齐。
#[must_use]
pub fn cookie_header(cookies: &[CookiePart<'_>]) -> String {
    let mut sorted: Vec<&CookiePart<'_>> = cookies.iter().collect();
    sorted.sort_by_key(|c| c.path.map(|p| std::cmp::Reverse(p.encode_utf16().count())));
    sorted
        .iter()
        .map(|c| format!("{}={}", c.name, c.value))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Cookie 登录：按 `;` 切开，丢掉解析不了的片段，其余**原样**（不去空白）
/// 用 `;` 接回。基线 `LoginPageController.validateCookie`，判据是
/// `Cookie.fromSetCookieValue(片段.trim())` 会不会抛。
#[must_use]
pub fn validate_cookie(cookie: &str) -> String {
    cookie
        .split(';')
        .filter(|segment| is_valid_cookie_pair(trim_like_baseline(segment)))
        .collect::<Vec<_>>()
        .join(";")
}

/// Cookie 登录：粘贴的整串 cookie → 存进账号的 (name, value)（#409）。
///
/// 只取 [`validate_cookie`] 认得的片段；名字与值去掉首尾空格 / 制表符，值从
/// 第一个 `=` 之后整段保留。同名的后者覆盖前者、位置不变（基线是 Map）。
///
/// 与基线 `LoginPageController.loginByCookie` 有两处刻意不同：基线拿**未过滤**
/// 的原文按 `;`、`=` 切开（输入框禁止输入空白），解析不了的片段会让
/// `Cookie(name, value)` 抛异常、整次登录失败；值里的 `=` 被 `skip(1).join()`
/// 吞掉。这里跳过解析不了的片段、去首尾空白，值原样保留。
#[must_use]
pub fn cookie_login_pairs(cookie: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for segment in cookie.split(';') {
        let segment = trim_like_baseline(segment);
        if !is_valid_cookie_pair(segment) {
            continue;
        }
        let Some((name, value)) = segment.split_once('=') else {
            continue;
        };
        let name = name.trim_matches([' ', '\t']).to_owned();
        let value = value.trim_matches([' ', '\t']).to_owned();
        match pairs.iter_mut().find(|(n, _)| *n == name) {
            Some((_, v)) => *v = value,
            None => pairs.push((name, value)),
        }
    }
    pairs
}

/// 基线 `String.trim` 去掉的空白：Unicode White_Space 再加 U+FEFF。
fn trim_like_baseline(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// 一个不含 `;` 的片段能否被基线 `Cookie.fromSetCookieValue` 解析。
///
/// 基线的规则（`_Cookie._parseSetCookieValue`）：跳过前导空格 / 制表符；
/// 名字到第一个 `=` 为止、去掉尾部空格 / 制表符、不能为空；`=` 之后必须
/// 还有字符（`a=` 会抛）；名字是 RFC 2616 token，值是 RFC 6265
/// cookie-octet（首尾一对双引号算值的一部分）。
fn is_valid_cookie_pair(segment: &str) -> bool {
    let is_ws = |b: &u8| *b == b' ' || *b == b'\t';
    let bytes = segment.as_bytes();
    let start = bytes.iter().position(|b| !is_ws(b)).unwrap_or(bytes.len());
    let rest = &bytes[start..];
    let Some(eq) = rest.iter().position(|&b| b == b'=') else {
        return false;
    };
    if eq + 1 >= rest.len() {
        return false;
    }
    let name = trim_end_ws(&rest[..eq]);
    if name.is_empty() || !name.iter().all(|&b| is_token_byte(b)) {
        return false;
    }
    let value_start = rest[eq + 1..]
        .iter()
        .position(|b| !is_ws(b))
        .map_or(rest.len(), |p| eq + 1 + p);
    is_cookie_value(trim_end_ws(&rest[value_start..]))
}

fn trim_end_ws(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .rposition(|&b| b != b' ' && b != b'\t')
        .map_or(0, |p| p + 1);
    &bytes[..end]
}

fn is_token_byte(b: u8) -> bool {
    const SEPARATORS: &[u8] = br#"()<>@,;:\"/[]?={}"#;
    b > b' ' && b < 0x7f && !SEPARATORS.contains(&b)
}

fn is_cookie_value(value: &[u8]) -> bool {
    let inner = match value {
        [b'"', inner @ .., b'"'] => inner,
        _ => value,
    };
    inner
        .iter()
        .all(|&b| (0x21..=0x7e).contains(&b) && !matches!(b, b'"' | b',' | b';' | b'\\'))
}

/// 设置页手填的 buvid 只留 ASCII 字母、数字、`-` 与 `_`（基线 buvid 设置
/// 对话框输入框的 `FilteringTextInputFormatter.allow(r"[a-z\d\-_]+",
/// caseSensitive: false)`：不合法的字符直接丢掉）。结果为空时基线不写。
#[must_use]
pub fn buvid_input(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn buvid_input_keeps_only_the_baseline_charset() {
        assert_eq!(buvid_input("XY12-ab_CD"), "XY12-ab_CD");
        assert_eq!(buvid_input(" XY 1/2：中\n"), "XY12");
        assert_eq!(buvid_input("！？"), "");
    }

    fn account(mid: &str, types: &[AccountType]) -> Account {
        Account::new(
            [
                ("DedeUserID".to_owned(), mid.to_owned()),
                ("bili_jct".to_owned(), format!("jct{mid}")),
            ],
            None,
            None,
            types.iter().copied().collect(),
            None,
        )
    }

    #[test]
    fn type_indices_match_the_baseline_enum() {
        // 存储里记的是下标：main, heartbeat, recommend, video。
        let idx: Vec<usize> = AccountType::ALL.iter().map(|t| t.index()).collect();
        assert_eq!(idx, [0, 1, 2, 3]);
        assert_eq!(AccountType::from_index(3), Some(AccountType::Video));
        assert_eq!(AccountType::from_index(4), None);
    }

    #[test]
    fn no_path_is_listed_twice() {
        let mut all: Vec<&str> = LOGIN_PATHS.to_vec();
        for t in AccountType::ALL {
            all.extend_from_slice(t.paths());
        }
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn unlisted_paths_use_main_and_matching_is_exact() {
        assert_eq!(
            request_account("/x/web-interface/nav"),
            RequestAccount::Slot(AccountType::Main)
        );
        // 去掉查询串的验证码接口不是同一条。
        assert_eq!(
            request_account("https://passport.bilibili.com/x/passport-login/captcha"),
            RequestAccount::Slot(AccountType::Main)
        );
        assert!(rejects_anonymous(HEARTBEAT_PATH));
        assert!(!rejects_anonymous("/x/v2/history/report"));
    }

    #[test]
    fn identity_needs_a_numeric_dede_user_id() {
        let a = account("42", &[]);
        let id = a.identity().unwrap();
        assert_eq!(id.mid, 42);
        assert_eq!(id.csrf.as_ref().map(|c| c.expose().as_str()), Some("jct42"));
        assert_eq!(
            id.headers,
            vec![
                ("env".to_owned(), "prod".to_owned()),
                ("app-key".to_owned(), "android64".to_owned()),
                ("x-bili-aurora-zone".to_owned(), "sh001".to_owned()),
                ("x-bili-mid".to_owned(), "42".to_owned()),
                ("x-bili-aurora-eid".to_owned(), "VVY".to_owned()),
            ]
        );
        assert!(identity_from_cookies([("DedeUserID", "abc")]).is_none());
        assert!(identity_from_cookies([("bili_jct", "x")]).is_none());
        let no_csrf = identity_from_cookies([("DedeUserID", "7")]).unwrap();
        assert!(no_csrf.csrf.is_none());
    }

    #[test]
    fn same_name_cookie_overwrites_in_place_and_buvid3_is_only_filled_when_missing() {
        let mut a = Account::new(
            [
                ("a".to_owned(), "1".to_owned()),
                ("b".to_owned(), "2".to_owned()),
                ("a".to_owned(), "3".to_owned()),
            ],
            None,
            None,
            BTreeSet::new(),
            None,
        );
        assert_eq!(a.cookies().collect::<Vec<_>>(), [("a", "3"), ("b", "2")]);
        a.ensure_buvid3(|| "gen".to_owned());
        a.ensure_buvid3(|| unreachable!());
        assert_eq!(a.cookie("buvid3"), Some("gen"));
    }

    #[test]
    fn slots_restore_from_accounts_and_history_falls_back_to_main() {
        let accounts = vec![
            account("1", &[AccountType::Main, AccountType::Video]),
            account("2", &[AccountType::Recommend]),
        ];
        let slots = AccountSlots::from_accounts(&accounts);
        assert_eq!(slots.get(AccountType::Main), Some(1));
        assert_eq!(slots.get(AccountType::Heartbeat), None);
        assert_eq!(slots.get(AccountType::Recommend), Some(2));
        assert_eq!(slots.history(), Some(1));
        assert_eq!(slots.for_request("/x/web-interface/popular"), Some(2));
        assert_eq!(slots.for_request("/x/tv/playurl"), Some(1));
        assert_eq!(slots.for_request(HEARTBEAT_PATH), None);
        assert_eq!(slots.for_request(LOGIN_PATHS[0]), None);
    }

    #[test]
    fn incognito_is_heartbeat_anonymous_with_accounts() {
        let accounts = vec![account("1", &[AccountType::Main, AccountType::Heartbeat])];
        let slots = AccountSlots::from_accounts(&accounts);
        assert!(!slots.incognito(true));
        assert!(!AccountSlots::default().incognito(false));
        let temp = slots.with_anonymous(AccountType::Heartbeat);
        assert!(temp.incognito(true));
        // 只改了这一个槽位：观看记录回退到主账号，详情页不带凭据。
        assert_eq!(temp.get(AccountType::Main), Some(1));
        assert_eq!(temp.history(), Some(1));
        assert_eq!(temp.for_request("/x/web-interface/wbi/view"), None);
        assert_eq!(slots.for_request("/x/web-interface/wbi/view"), Some(1));
    }

    #[test]
    fn set_moves_the_type_between_accounts() {
        let mut accounts = vec![
            account("1", &[AccountType::Main, AccountType::Heartbeat]),
            account("2", &[]),
        ];
        let mut slots = AccountSlots::from_accounts(&accounts);
        assert_eq!(slots.history(), Some(1));

        let change = slots.set(&mut accounts, AccountType::Heartbeat, Some(2));
        assert_eq!(change, SlotChange::default());
        assert_eq!(accounts[0].types, [AccountType::Main].into());
        assert_eq!(accounts[1].types, [AccountType::Heartbeat].into());
        assert_eq!(slots.history(), Some(2));

        let change = slots.set(&mut accounts, AccountType::Main, None);
        assert!(change.main_logged_out);
        assert!(accounts[0].types.is_empty());
        assert_eq!(AccountSlots::from_accounts(&accounts), slots);
    }

    #[test]
    fn upsert_login_replaces_same_mid_and_keeps_its_slots() {
        let mut accounts = vec![account("1", &[AccountType::Main]), account("2", &[])];
        let slots = AccountSlots::from_accounts(&accounts);
        let mut fresh = account("1", &[]);
        fresh.set_cookie("SESSDATA".to_owned(), "new".to_owned());
        assert_eq!(slots.upsert_login(&mut accounts, fresh), Some(0));
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].cookie("SESSDATA"), Some("new"));
        assert_eq!(accounts[0].types, [AccountType::Main].into());

        assert_eq!(
            slots.upsert_login(&mut accounts, account("3", &[])),
            Some(2)
        );
        let broken = Account::new([], None, None, BTreeSet::new(), None);
        assert_eq!(slots.upsert_login(&mut accounts, broken), None);
    }

    #[test]
    fn remove_resets_slots_and_reports_main_logout() {
        let mut accounts = vec![
            account("1", &[AccountType::Main]),
            account("2", &[AccountType::Video]),
        ];
        let mut slots = AccountSlots::from_accounts(&accounts);
        let change = slots.remove(&mut accounts, &[2]);
        assert!(!change.main_logged_out);
        assert_eq!(slots.get(AccountType::Video), None);
        assert_eq!(accounts.len(), 1);
        assert!(slots.remove(&mut accounts, &[1]).main_logged_out);
    }

    #[test]
    fn debug_does_not_print_cookies() {
        let s = format!("{:?}", account("42", &[]));
        assert!(!s.contains("jct42"), "{s}");
        assert!(!s.contains("DedeUserID"), "{s}");
    }

    #[test]
    fn cookie_login_pairs_trims_filters_and_keeps_equals_in_values() {
        let pairs = cookie_login_pairs(
            " SESSDATA=a%2Cb; bili_jct=j ;DedeUserID=42;bad; x=; tok=ab==;DedeUserID=43",
        );
        let got: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("SESSDATA", "a%2Cb"),
                ("bili_jct", "j"),
                ("DedeUserID", "43"),
                ("tok", "ab=="),
            ]
        );
        assert!(cookie_login_pairs("").is_empty());
        assert!(cookie_login_pairs("garbage").is_empty());
    }
}
