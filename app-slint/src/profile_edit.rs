//! 编辑资料页与空间隐私设置页（#469，EPIC #352 模块 6）。
//!
//! 对应 Flutter `EditProfilePage`（`/editProfile`）与 `SpaceSettingPage` /
//! `SpaceSettingController`（`/spaceSetting`）。两页都只在自己的空间出现：
//! 关注按钮在看自己时是「编辑资料」，右上角菜单的「空间设置」（#460）。
//!
//! 接口都在 Rust：取资料 / 改一项 / 上传头像是 `bili_api::profile`（#458），
//! 隐私设置是 `bili_api::user::{fetch_space_setting, space_setting_mod}`；
//! 改名要几个币、长度上限、改完后的本地资料在 `bili_domain::profile`，隐私
//! 开关的开 / 关判据（反相项）在 `bili_domain::user::privacy_is_on /
//! privacy_value`（Flutter 同改）。这里只管什么时候发、弹什么框、把结果摆上去。
//!
//! 与 Flutter 的差别：
//! - **头像不裁剪**：基线只在移动端用 `image_cropper` 裁成圆形 1:1，桌面本来
//!   就不裁；Slint 目前只有桌面，选图（系统文件对话框）后直接上传。
//! - **生日**用 Slint 自带的日期选择框（`DatePickerPopup`）。
//! - **头像挂件 / 哔哩哔哩认证**基线是应用内网页，这里用系统浏览器打开。
//! - **隐私开关即时提交**（issue 的要求）：拨一下就只提交这一项，失败拨回去
//!   并提示；基线是离开页面时整批提交一次。
//!
//! 账号：全部主账号（基线 `RustUser._context` 用 `Accounts.main`）。
//!
//! 调试（`KK_NAV`）：`profile` 打开编辑资料页，`profile-edit=uname|sign` 弹
//! 输入框，`profile-text=字` 写进输入框，`profile-ok` 点「确定」，`profile-sex`
//! 弹性别框、`profile-sex=n` 选（1 男、0 保密、2 女），`profile-birthday` 弹
//! 日期框、`profile-birthday=yyyy-MM-dd` 直接提交，`profile-face=<本地图片>`
//! 跳过文件对话框上传头像；`privacy` 打开隐私设置页，`privacy-toggle=n` 拨第
//! n 项。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::http::{RequestContext, TransportConfig};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::profile::{self, MyInfo, ProfileField};
use bili_domain::user::{self as user_rules, PrivacySetting};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::Session;
use crate::{AppWindow, FeedPhase, PrivacyRow, ProfileEdit, SpaceSetting};

/// 编辑资料页的页号（`app.slint` 的 `page`）。
pub const PROFILE_PAGE: i32 = 37;
/// 空间隐私设置页。
pub const PRIVACY_PAGE: i32 = 38;

/// 头像挂件、认证两个入口（基线 `PageUtils.inAppWebview` 的地址）。
const PENDANT_URL: &str = "https://www.bilibili.com/h5/mall/pendant/home";
const OFFICIAL_URL: &str = "https://account.bilibili.com/official/mobile/home";

/// 上传成功后隔多久再取资料（基线 `Timer(500ms)`：服务端换头像有延迟）。
const FACE_REFRESH_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Default)]
struct Profile {
    info: Option<MyInfo>,
    /// 每次打开 / 重取加一，丢掉过期的取数结果。
    generation: u64,
    /// 正在提交的那一项（防连点；昵称重发会再扣币）。
    updating: bool,
    uploading: bool,
}

#[derive(Default)]
struct Privacy {
    items: Vec<PrivacySetting>,
    rows: Rc<VecModel<PrivacyRow>>,
    generation: u64,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    covers: Arc<Covers>,
    profile: Profile,
    privacy: Privacy,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn toast(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>, session: Arc<Session>) {
    let ui = app.global::<ProfileEdit>();
    ui.on_retry(load_info);
    ui.on_face_clicked(pick_face);
    ui.on_name_clicked(|| edit_text(ProfileField::Uname));
    ui.on_sign_clicked(|| edit_text(ProfileField::Sign));
    ui.on_sex_clicked(show_sex);
    ui.on_birthday_clicked(show_birthday);
    ui.on_pendant_clicked(|| open_url(PENDANT_URL));
    ui.on_official_clicked(|| open_url(OFFICIAL_URL));
    ui.on_uid_clicked(copy_uid);
    ui.on_edit_accept(accept_text);
    ui.on_edit_cancel(close_edit);
    ui.on_text_edited(clamp_text);
    ui.on_sex_picked(|sex| {
        close_sex();
        update(ProfileField::Sex, sex.to_string());
    });
    ui.on_sex_cancel(close_sex);
    ui.on_birthday_picked(pick_birthday);

    let privacy = app.global::<SpaceSetting>();
    privacy.on_retry(load_privacy);
    privacy.on_toggle(toggle_privacy);

    let rows = Rc::new(VecModel::default());
    privacy.set_rows(ModelRc::from(rows.clone()));
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        covers,
        profile: Profile::default(),
        privacy: Privacy {
            rows,
            ..Privacy::default()
        },
    }));
}

/// 主账号的 Web 上下文（带 cookie 与 csrf）；没登录时报「账号未登录」。
fn main_context(session: &Session) -> Result<RequestContext, DomainError> {
    session
        .main_account()
        .as_ref()
        .and_then(bili_api::account_request::web_context)
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))
}

fn open_url(url: &str) {
    if let Err(e) = webbrowser::open(url) {
        eprintln!("[profile] 打开 {url} 失败：{e}");
        toast("打开失败");
    }
}

// ------------------------------------------------------------ 编辑资料

/// 空间页关注按钮（看自己时是「编辑资料」）。基线每次进来都取一次资料。
pub fn open_profile() {
    with_state(|s| {
        s.profile.info = None;
        s.profile.updating = false;
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<ProfileEdit>();
            ui.set_edit_field(0);
            ui.set_sex_shown(false);
            ui.set_uploading(s.profile.uploading);
            app.invoke_open_page(PROFILE_PAGE);
        }
    });
    load_info();
}

fn load_info() {
    let job = with_state(|s| {
        s.profile.generation += 1;
        if let Some(app) = s.window.upgrade() {
            app.global::<ProfileEdit>().set_phase(FeedPhase::Loading);
        }
        (s.profile.generation, s.rt.clone(), s.session.clone())
    });
    let Some((generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_info(&session).await;
        let _ = slint::invoke_from_event_loop(move || info_loaded(generation, result));
    });
}

/// 取资料：APP 域、APP 签名，不带 Cookie（基线 `RustUser.myInfo`）。
async fn fetch_info(session: &Session) -> Result<MyInfo, DomainError> {
    let account = session.main_account();
    let mut ctx = main_context(session)?;
    bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
    ctx.cookie = None;
    let access_key = bili_api::account_request::access_key(account.as_ref());
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::profile::fetch_my_info(
        &transport,
        &ctx,
        access_key.as_deref(),
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await
}

fn info_loaded(generation: u64, result: Result<MyInfo, DomainError>) {
    with_state(|s| {
        if s.profile.generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<ProfileEdit>();
        match result {
            Ok(info) => {
                s.profile.info = Some(info);
                publish_info(s);
                ui.set_phase(FeedPhase::Ready);
            }
            Err(e) => {
                crate::login::note_error_code(e.code());
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

/// 性别的中文名（文案，留在宿主；基线 `_sex`）。
fn sex_text(sex: Option<i64>) -> &'static str {
    match sex {
        Some(0) => "保密",
        Some(1) => "男",
        Some(2) => "女",
        _ => "未知",
    }
}

fn publish_info(s: &State) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let Some(info) = s.profile.info.as_ref() else {
        return;
    };
    let ui = app.global::<ProfileEdit>();
    ui.set_name(info.name.as_deref().unwrap_or_default().into());
    ui.set_sign(info.sign.as_deref().unwrap_or_default().into());
    ui.set_birthday(info.birthday.as_deref().unwrap_or_default().into());
    ui.set_sex(i32::try_from(info.sex.unwrap_or(-1)).unwrap_or(-1));
    ui.set_sex_text(sex_text(info.sex).into());
    ui.set_uid(info.mid.map(|m| m.to_string()).unwrap_or_default().into());
    publish_face(s, None);
}

fn publish_face(s: &State, px: Option<crate::covers::Pixels>) {
    let Some(app) = s.window.upgrade() else {
        return;
    };
    let ui = app.global::<ProfileEdit>();
    if let Some(px) = px {
        ui.set_face(Image::from_rgba8(px));
        return;
    }
    ui.set_face(Image::default());
    let raw = s
        .profile
        .info
        .as_ref()
        .and_then(|i| i.face.clone())
        .unwrap_or_default();
    if raw.is_empty() {
        return;
    }
    let url = image_url::thumbnail(&raw, image_url::DEFAULT_QUALITY);
    if let Some(px) = s.covers.cached(&url) {
        ui.set_face(Image::from_rgba8(px));
        return;
    }
    let covers = s.covers.clone();
    s.rt.spawn(async move {
        if let Some(px) = covers.load(&url).await {
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| {
                    let same = s.profile.info.as_ref().and_then(|i| i.face.as_deref())
                        == Some(raw.as_str());
                    if same {
                        publish_face(s, Some(px));
                    }
                });
            });
        }
    });
}

/// 点昵称 / 签名：昵称要先看硬币够不够（规则在 `bili_domain::profile`）。
fn edit_text(field: ProfileField) {
    let current = with_state(|s| {
        s.profile.info.as_ref().map(|i| match field {
            ProfileField::Uname => (i.name.clone().unwrap_or_default(), i.coins),
            _ => (i.sign.clone().unwrap_or_default(), i.coins),
        })
    })
    .flatten();
    let Some((text, coins)) = current else {
        return;
    };
    if field == ProfileField::Uname && !profile::can_rename(coins) {
        toast("硬币不足");
        return;
    }
    if let Some(app) = window() {
        let ui = app.global::<ProfileEdit>();
        ui.set_edit_original(text.as_str().into());
        ui.set_edit_text(text.as_str().into());
        ui.set_edit_field(field_code(field));
    }
}

fn field_code(field: ProfileField) -> i32 {
    match field {
        ProfileField::Uname => 1,
        _ => 2,
    }
}

fn close_edit() {
    if let Some(app) = window() {
        app.global::<ProfileEdit>().set_edit_field(0);
    }
}

/// 输入框超长时截断写回（上限 `ProfileField::max_chars`，按字符数）。
fn clamp_text(text: slint::SharedString) {
    let Some(app) = window() else { return };
    let ui = app.global::<ProfileEdit>();
    let field = match ui.get_edit_field() {
        1 => ProfileField::Uname,
        2 => ProfileField::Sign,
        _ => return,
    };
    let Some(max) = field.max_chars().and_then(|m| usize::try_from(m).ok()) else {
        return;
    };
    if text.chars().count() > max {
        let clamped: String = text.chars().take(max).collect();
        ui.set_edit_text(clamped.into());
    }
}

/// 输入框「确定」（基线：与原值相同提示，否则提交；成功后关框）。
fn accept_text(text: slint::SharedString) {
    let Some(app) = window() else { return };
    let ui = app.global::<ProfileEdit>();
    let (field, title) = match ui.get_edit_field() {
        1 => (ProfileField::Uname, "昵称"),
        2 => (ProfileField::Sign, "个性签名"),
        _ => return,
    };
    if text == ui.get_edit_original() {
        toast(&format!("与原{title}相同"));
        return;
    }
    update(field, text.to_string());
}

fn show_sex() {
    if let Some(app) = window() {
        app.global::<ProfileEdit>().set_sex_shown(true);
    }
}

fn close_sex() {
    if let Some(app) = window() {
        app.global::<ProfileEdit>().set_sex_shown(false);
    }
}

/// 弹日期框：初值是现在的生日，解析不了用 2000-01-01。
fn show_birthday() {
    let Some(app) = window() else { return };
    let ui = app.global::<ProfileEdit>();
    let (y, m, d) = parse_date(&ui.get_birthday()).unwrap_or((2000, 1, 1));
    ui.set_date_year(y);
    ui.set_date_month(m);
    ui.set_date_day(d);
    // 页面盯着这个数，一变就弹 `DatePickerPopup`（弹窗只能在组件里 show）。
    ui.set_date_token(ui.get_date_token().wrapping_add(1));
}

/// 日期框选好了。基线的日期框最晚只能选到今天（`lastDate: now`），Slint 的
/// 日期框没有上限，选了以后的日子就提示、不提交。
fn pick_birthday(y: i32, m: i32, d: i32) {
    let picked = format_date(y, m, d);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    if picked > today {
        toast("出生日期不能晚于今天");
        return;
    }
    update(ProfileField::Birthday, picked);
}

fn parse_date(text: &str) -> Option<(i32, i32, i32)> {
    let mut it = text.trim().splitn(3, '-').map(|p| p.parse::<i32>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// 生日提交的格式 `yyyy-MM-dd`（基线 `DateFormatUtils.longFormat`）。
fn format_date(y: i32, m: i32, d: i32) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// 改一项资料（基线 `_update`）。`value`：性别 `0/1/2`、生日 `yyyy-MM-dd`。
fn update(field: ProfileField, value: String) {
    let job = with_state(|s| {
        if s.profile.updating || s.profile.info.is_none() {
            return None;
        }
        s.profile.updating = true;
        Some((s.rt.clone(), s.session.clone(), s.profile.generation))
    })
    .flatten();
    let Some((rt, session, generation)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = send_update(&session, field, &value).await;
        let _ = slint::invoke_from_event_loop(move || {
            updated(generation, field, &value, result);
        });
    });
}

async fn send_update(
    session: &Session,
    field: ProfileField,
    value: &str,
) -> Result<(), DomainError> {
    let access_key = bili_api::account_request::access_key(session.main_account().as_ref())
        .filter(|k| !k.is_empty())
        .ok_or_else(|| DomainError::new(ErrorKind::Auth, "请退出账号后重新登录"))?;
    let ctx = main_context(session)?;
    let transport = ReqwestTransport::new(TransportConfig::default());
    bili_api::profile::update_profile(
        &transport,
        &ctx,
        &access_key,
        field,
        value,
        bili_api::defaults::APP_KEY,
        bili_api::defaults::APP_SEC,
        chrono::Utc::now().timestamp(),
    )
    .await
}

fn updated(generation: u64, field: ProfileField, value: &str, result: Result<(), DomainError>) {
    let outcome = with_state(|s| {
        s.profile.updating = false;
        if s.profile.generation != generation {
            return None;
        }
        Some(match result {
            Ok(()) => {
                let next = s.profile.info.as_ref().map(|i| i.with_update(field, value));
                if next.is_some() {
                    s.profile.info = next;
                }
                publish_info(s);
                Ok(())
            }
            Err(e) => Err(e.detail().to_owned()),
        })
    })
    .flatten();
    match outcome {
        Some(Ok(())) => {
            toast("修改成功");
            close_edit();
        }
        Some(Err(e)) => toast(if e.is_empty() { "修改失败" } else { &e }),
        None => {}
    }
}

/// 点头像：系统文件对话框选图（模态，返回前事件循环停着）。
fn pick_face() {
    if with_state(|s| s.profile.uploading).unwrap_or(true) {
        return;
    }
    let picked = rfd::FileDialog::new()
        .set_title("选择头像")
        .add_filter("图片", &["jpg", "jpeg", "png", "webp", "bmp"])
        .pick_file();
    if let Some(path) = picked {
        upload_face(&path.to_string_lossy());
    }
}

/// 上传一张本地图片当头像。调试入口 `profile-face=<路径>` 也走这里。
pub fn upload_face(path: &str) {
    // 基线按 MIME 拦 GIF（服务端不收动图头像）。
    if std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
    {
        toast("不能选GIF");
        return;
    }
    let job = with_state(|s| {
        if s.profile.uploading {
            return None;
        }
        s.profile.uploading = true;
        if let Some(app) = s.window.upgrade() {
            app.global::<ProfileEdit>().set_uploading(true);
        }
        Some((s.rt.clone(), s.session.clone()))
    })
    .flatten();
    let Some((rt, session)) = job else {
        return;
    };
    let path = path.to_owned();
    rt.spawn(async move {
        let result = match main_context(&session) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::profile::upload_face(&transport, &ctx, &path).await
            }
            Err(e) => Err(e),
        };
        let ok = result.is_ok();
        let _ = slint::invoke_from_event_loop(move || face_uploaded(result));
        if ok {
            tokio::time::sleep(FACE_REFRESH_DELAY).await;
            let _ = slint::invoke_from_event_loop(|| {
                load_info();
                // 顶栏头像跟着换（基线 `accountService.face`）。
                crate::login::refresh_user(false);
            });
        }
    });
}

fn face_uploaded(result: Result<(), DomainError>) {
    with_state(|s| {
        s.profile.uploading = false;
        if let Some(app) = s.window.upgrade() {
            app.global::<ProfileEdit>().set_uploading(false);
        }
    });
    match result {
        Ok(()) => toast("修改成功"),
        Err(e) => toast(if e.detail().is_empty() {
            "上传失败"
        } else {
            e.detail()
        }),
    }
}

/// 返回键先关编辑资料页上的框（输入框、性别框）。关了一个返回真。
pub fn close_top() -> bool {
    let Some(app) = window() else { return false };
    let ui = app.global::<ProfileEdit>();
    if ui.get_edit_field() != 0 {
        ui.set_edit_field(0);
        true
    } else if ui.get_sex_shown() {
        ui.set_sex_shown(false);
        true
    } else {
        false
    }
}

fn copy_uid() {
    let Some(app) = window() else { return };
    let uid = app.global::<ProfileEdit>().get_uid();
    if !uid.is_empty() {
        crate::share::copy_text(&app, &uid, "已复制");
    }
}

// ------------------------------------------------------------ 隐私设置

/// 隐私开关的标题（文案，留在宿主；与 Flutter `RustUser.privacyLabels` 同表）。
fn privacy_label(key: &str) -> &str {
    match key {
        "fav_video" => "公开我的收藏",
        "bangumi" => "公开我的追番追剧",
        "comic" => "公开我的追漫",
        "coins_video" => "公开最近投币的视频",
        "likes_video" => "公开最近点赞的视频",
        "played_game" => "公开最近玩过的游戏",
        "dress_up" => "公开拥有的粉丝装扮",
        "disable_following" => "公开我的关注列表",
        "disable_show_fans" => "公开我的粉丝列表",
        "close_space_medal" => "公开佩戴的粉丝勋章",
        "only_show_wearing" => "勋章墙公开显示所有粉丝勋章",
        "disable_show_school" => "公开学校信息",
        "live_playback" => "投稿视频列表中展现直播回放",
        "charge_video" => "投稿视频列表中展现包月充电专属视频",
        "lesson_video" => "投稿视频列表中展现课堂视频",
        other => other,
    }
}

/// 空间页右上角菜单「空间设置」（#460 的菜单项）。
pub fn open_privacy() {
    if let Some(app) = window() {
        app.invoke_open_page(PRIVACY_PAGE);
    }
    load_privacy();
}

fn load_privacy() {
    let job = with_state(|s| {
        s.privacy.generation += 1;
        s.privacy.items.clear();
        s.privacy.rows.set_vec(Vec::new());
        if let Some(app) = s.window.upgrade() {
            app.global::<SpaceSetting>().set_phase(FeedPhase::Loading);
        }
        (s.privacy.generation, s.rt.clone(), s.session.clone())
    });
    let Some((generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = async {
            let mid = session
                .main_account()
                .and_then(|a| a.mid())
                .ok_or_else(|| DomainError::new(ErrorKind::Auth, "账号未登录"))?;
            let ctx = main_context(&session)?;
            let transport = ReqwestTransport::new(TransportConfig::default());
            bili_api::user::fetch_space_setting(&transport, &ctx, mid).await
        }
        .await;
        let _ = slint::invoke_from_event_loop(move || privacy_loaded(generation, result));
    });
}

fn privacy_loaded(generation: u64, result: Result<Vec<PrivacySetting>, DomainError>) {
    with_state(|s| {
        if s.privacy.generation != generation {
            return;
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<SpaceSetting>();
        match result {
            // 基线：一项都没有时显示错误态（可重试）。
            Ok(items) if items.is_empty() => {
                ui.set_error("".into());
                ui.set_phase(FeedPhase::Error);
            }
            Ok(items) => {
                s.privacy.items = items;
                let rows = s
                    .privacy
                    .items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| privacy_row(&s.privacy.items, i, item))
                    .collect::<Vec<_>>();
                s.privacy.rows.set_vec(rows);
                ui.set_phase(FeedPhase::Ready);
            }
            Err(e) => {
                crate::login::note_error_code(e.code());
                ui.set_error(e.detail().into());
                ui.set_phase(FeedPhase::Error);
            }
        }
    });
}

fn privacy_row(items: &[PrivacySetting], i: usize, item: &PrivacySetting) -> PrivacyRow {
    PrivacyRow {
        label: privacy_label(&item.key).into(),
        on: user_rules::privacy_is_on(item.reversed, item.value),
        // 每组第一项上面是一道粗分隔（基线三个 SliverList 之间的 dividerL）。
        group_start: i == 0 || items.get(i - 1).is_some_and(|p| p.group != item.group),
        busy: false,
    }
}

/// 拨第 `i` 项：先改界面，再只提交这一项；失败拨回去并提示。
fn toggle_privacy(i: i32) {
    let job = with_state(|s| {
        let i = usize::try_from(i).ok()?;
        let item = s.privacy.items.get(i)?;
        let mut row = s.privacy.rows.row_data(i)?;
        if row.busy {
            return None;
        }
        let on = !user_rules::privacy_is_on(item.reversed, item.value);
        let value = user_rules::privacy_value(item.reversed, on);
        row.on = on;
        row.busy = true;
        s.privacy.rows.set_row_data(i, row);
        Some((
            i,
            item.key.clone(),
            value,
            s.privacy.generation,
            s.rt.clone(),
            s.session.clone(),
        ))
    })
    .flatten();
    let Some((i, key, value, generation, rt, session)) = job else {
        return;
    };
    rt.spawn(async move {
        let result = match main_context(&session) {
            Ok(ctx) => {
                let transport = ReqwestTransport::new(TransportConfig::default());
                bili_api::user::space_setting_mod(&transport, &ctx, vec![(key, value.to_string())])
                    .await
            }
            Err(e) => Err(e),
        };
        let _ = slint::invoke_from_event_loop(move || {
            privacy_saved(generation, i, value, result);
        });
    });
}

fn privacy_saved(generation: u64, i: usize, value: i64, result: Result<(), DomainError>) {
    let error = with_state(|s| {
        if s.privacy.generation != generation {
            return None;
        }
        let item = s.privacy.items.get_mut(i)?;
        let mut row = s.privacy.rows.row_data(i)?;
        row.busy = false;
        let error = match result {
            Ok(()) => {
                item.value = Some(value);
                None
            }
            Err(e) => Some(e.detail().to_owned()),
        };
        row.on = user_rules::privacy_is_on(item.reversed, item.value);
        s.privacy.rows.set_row_data(i, row);
        error
    })
    .flatten();
    if let Some(e) = error {
        toast(if e.is_empty() { "修改失败" } else { &e });
    }
}

// ------------------------------------------------------------ 调试

/// `KK_NAV` 的 `profile…` 动作（`rest` 是去掉 `profile` 之后的部分）。
pub fn debug_run(rest: &str) {
    let Some(app) = window() else { return };
    let ui = app.global::<ProfileEdit>();
    if rest.is_empty() {
        open_profile();
    } else if let Some(f) = rest.strip_prefix("-edit=") {
        edit_text(if f == "uname" {
            ProfileField::Uname
        } else {
            ProfileField::Sign
        });
    } else if let Some(t) = rest.strip_prefix("-text=") {
        ui.set_edit_text(t.into());
    } else if rest == "-ok" {
        accept_text(ui.get_edit_text());
    } else if rest == "-sex" {
        show_sex();
    } else if let Some(n) = rest
        .strip_prefix("-sex=")
        .and_then(|n| n.parse::<i32>().ok())
    {
        ui.invoke_sex_picked(n);
    } else if rest == "-birthday" {
        show_birthday();
    } else if let Some(d) = rest.strip_prefix("-birthday=") {
        if let Some((y, m, d)) = parse_date(d) {
            update(ProfileField::Birthday, format_date(y, m, d));
        }
    } else if let Some(p) = rest.strip_prefix("-face=") {
        upload_face(p);
    }
}

/// `KK_NAV` 的 `privacy…` 动作。
pub fn debug_run_privacy(rest: &str) {
    if rest.is_empty() {
        open_privacy();
    } else if let Some(n) = rest.strip_prefix("-toggle=").and_then(|n| n.parse().ok()) {
        toggle_privacy(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_parse_and_format_like_the_baseline() {
        assert_eq!(parse_date("1999-02-03"), Some((1999, 2, 3)));
        assert_eq!(parse_date("bad"), None);
        assert_eq!(format_date(1, 2, 3), "0001-02-03");
        assert_eq!(format_date(2024, 12, 31), "2024-12-31");
    }

    #[test]
    fn every_privacy_key_has_a_label() {
        for key in [
            "fav_video",
            "bangumi",
            "comic",
            "coins_video",
            "likes_video",
            "played_game",
            "dress_up",
            "disable_following",
            "disable_show_fans",
            "close_space_medal",
            "only_show_wearing",
            "disable_show_school",
            "live_playback",
            "charge_video",
            "lesson_video",
        ] {
            assert_ne!(privacy_label(key), key, "{key} 没有标题");
        }
    }
}
