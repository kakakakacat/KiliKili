//! WebDAV 设置（#626，设置首页第 [`CATEGORY`] 类；对应基线
//! `WebDavSettingPage` 与 `WebDav`，v0.1.0:lib/pages/webdav/）。
//!
//! - **输入框**：地址、用户、密码（默认隐藏，右边按钮显隐）、路径，打开时按
//!   设置填（`webdavUri` / `webdavUsername` / `webdavPassword` /
//!   `webdavDirectory`，路径默认 `/`）。改了不立即写，点右下角保存才写。
//! - **保存**：四项整份写进设置；地址为空就到此为止（不提示，同基线），否则
//!   连一次（逐级建目录，[`WebDavClient::connect`]）提示「配置成功」或
//!   「配置失败: 原因」。
//! - **备份设置 / 恢复设置**：用的是**已保存**的配置（基线 `_getConfig` 读
//!   `Pref`，不读输入框）。备份把设置导出（`bili_store::backup::export_settings`，
//!   四空格缩进）写成 `<路径>/KiliKili/kilikili_settings_<平台>.json`；恢复读回、
//!   按 `bili_store::backup::import_settings` 整份换掉设置（设备 buvid 写回
//!   凭据并立即用上）。提示文字同基线：连不上时「备份失败，请检查配置: 原因」/
//!   「恢复失败，请检查配置: 原因」，之后的失败「备份失败: 原因」/
//!   「恢复失败: 原因」，成功「备份成功」/「恢复成功」。
//! - **恢复之后**：同基线只提示「恢复成功」、不提示重启。按需读设置的地方
//!   （各设置页、打开视频 / 页面时读的项）立刻是新值；启动时读一次的（网络
//!   设置、主题等）同基线下次启动生效。输入框不跟着刷新（基线的输入框也
//!   保留恢复前的字）。
//!
//! 与基线的差异：连接不缓存（见 `bili_api::webdav` 模块说明），每次备份 /
//! 恢复都重新建一次目录。
//!
//! 调试：`KK_NAV=…:settings-webdav` 打开本页（竖屏进二级页），
//! `settings-webdav-field=k:文本` 填第 k 个输入框（0 地址、1 用户、2 密码、
//! 3 路径），`settings-webdav-save` / `-backup` / `-restore` 点三个按钮（会真的
//! 写设置、连服务器，配 `KK_STORE` 用）。

use bili_api::webdav::{WebDavClient, WebDavConfig};
use bili_domain::settings::{HostPlatform, Settings};
use bili_store::credentials::Credentials;
use slint::ComponentHandle;

use super::{CATEGORY_PAGE, render, toast, window, with_state};
use crate::{AppWindow, SettingsUi};

/// 在设置首页分类里的下标（基线 `SettingType.webdavSetting`）。
pub const CATEGORY: usize = 9;

const KEY_URI: &str = "webdavUri";
const KEY_USERNAME: &str = "webdavUsername";
const KEY_PASSWORD: &str = "webdavPassword";
const KEY_DIRECTORY: &str = "webdavDirectory";

pub fn install(app: &AppWindow) {
    let ui = app.global::<SettingsUi>();
    ui.on_webdav_save(save);
    ui.on_webdav_backup(backup);
    ui.on_webdav_restore(restore);
}

/// 选中本类时按设置填输入框（基线每次建页面都从 `Pref` 读）。
pub fn open() {
    let Some(s) = with_state(|st| st.store.settings()) else {
        return;
    };
    let Some(app) = window() else { return };
    let ui = app.global::<SettingsUi>();
    ui.set_webdav_uri(s.string(KEY_URI).into());
    ui.set_webdav_username(s.string(KEY_USERNAME).into());
    ui.set_webdav_password(s.string(KEY_PASSWORD).into());
    ui.set_webdav_directory(s.string(KEY_DIRECTORY).into());
}

/// 备份文件名里的平台（基线 `DeviceUtils.platformName`）。
fn file_name() -> String {
    bili_api::webdav::backup_file_name(bili_store::backup::platform_name(HostPlatform::current()))
}

/// 在运行时上跑 `fut`，结果回到界面线程交给 `done`。
fn spawn<T: Send + 'static>(
    fut: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(T) + Send + 'static,
) {
    let Some(rt) = with_state(|s| s.rt.clone()) else {
        return;
    };
    rt.spawn(async move {
        let out = fut.await;
        let _ = slint::invoke_from_event_loop(move || done(out));
    });
}

/// 右下角保存：写设置，地址不空时测一次连接。
fn save() {
    let Some(app) = window() else { return };
    let ui = app.global::<SettingsUi>();
    let uri = ui.get_webdav_uri().to_string();
    let fields = [
        (KEY_URI, uri.clone()),
        (KEY_USERNAME, ui.get_webdav_username().to_string()),
        (KEY_PASSWORD, ui.get_webdav_password().to_string()),
        (KEY_DIRECTORY, ui.get_webdav_directory().to_string()),
    ];
    let Some(settings) = with_state(|s| {
        for (k, v) in fields {
            s.store.set_setting(k, v);
        }
        s.store.settings()
    }) else {
        return;
    };
    if uri.is_empty() {
        return;
    }
    let config = WebDavConfig::from_settings(&settings);
    spawn(
        async move { WebDavClient::connect(&config).await.map(|_| ()) },
        |r| match r {
            Ok(()) => toast("配置成功"),
            Err(e) => toast(&format!("配置失败: {e}")),
        },
    );
}

/// 当前凭据里只有设置备份要的那部分（设备 buvid）。
fn creds_snapshot() -> Option<Credentials> {
    with_state(|s| Credentials {
        anonymous: s.session.credentials().anonymous(),
        ..Credentials::default()
    })
}

fn backup() {
    let Some(settings) = with_state(|s| s.store.settings()) else {
        return;
    };
    let Some(creds) = creds_snapshot() else {
        return;
    };
    // 与连接用同一份设置快照（基线的注释）。
    let config = WebDavConfig::from_settings(&settings);
    let data = bili_store::backup::pretty(&bili_store::backup::export_settings(&settings, &creds));
    let name = file_name();
    spawn(
        async move {
            let client = match WebDavClient::connect(&config).await {
                Ok(c) => c,
                Err(e) => return format!("备份失败，请检查配置: {e}"),
            };
            match client.backup(&name, data.into_bytes()).await {
                Ok(()) => "备份成功".to_owned(),
                Err(e) => format!("备份失败: {e}"),
            }
        },
        |msg| toast(&msg),
    );
}

fn restore() {
    let Some(settings) = with_state(|s| s.store.settings()) else {
        return;
    };
    let config = WebDavConfig::from_settings(&settings);
    let name = file_name();
    spawn(
        async move {
            let client = WebDavClient::connect(&config)
                .await
                .map_err(|e| format!("恢复失败，请检查配置: {e}"))?;
            client
                .restore(&name)
                .await
                .map_err(|e| format!("恢复失败: {e}"))
        },
        |r| {
            let msg = match r.and_then(|bytes| apply(&bytes).map_err(|e| format!("恢复失败: {e}")))
            {
                Ok(()) => "恢复成功".to_owned(),
                Err(msg) => msg,
            };
            toast(&msg);
        },
    );
}

/// 把读回的备份换成当前设置（界面线程）。
fn apply(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    apply_json(&json)
}

/// 把一份设置备份（`{"setting":…, "video":…}`）整份换成当前设置并落盘，设备
/// buvid 写回凭据并立即用上。WebDAV 恢复与关于页「导入设置」（#627）共用。
pub(super) fn apply_json(json: &serde_json::Value) -> Result<(), String> {
    let (store, session) = with_state(|s| (s.store.clone(), s.session.clone()))
        .ok_or_else(|| "设置页还没装好".to_owned())?;
    let mut creds = Credentials {
        anonymous: session.credentials().anonymous(),
        ..Credentials::default()
    };
    let before = creds.anonymous.device_buvid.clone();
    let (next, report) = import(&store.settings(), &mut creds, json)?;
    if !report.skipped.is_empty() {
        eprintln!(
            "导入设置：这些项没认出来，跳过：{}",
            report.skipped.join("、")
        );
    }
    store.replace_settings(next);
    if creds.anonymous.device_buvid != before
        && let Some(buvid) = creds.anonymous.device_buvid
    {
        session.set_device_buvid(buvid.expose().clone());
    }
    // 设置页开着别的分类时（横屏右栏）按新值重摆。
    render();
    Ok(())
}

fn import(
    current: &Settings,
    creds: &mut Credentials,
    json: &serde_json::Value,
) -> Result<(Settings, bili_store::settings::SettingsImportReport), String> {
    bili_store::backup::import_settings(current, creds, json).map_err(|e| e.to_string())
}

/// 调试入口（`settings-webdav…`，见模块说明）。
pub fn debug_run(rest: &str) -> bool {
    if rest.is_empty() {
        super::select(CATEGORY);
        if let Some(app) = window() {
            let size = app.window().size();
            if size.width <= size.height {
                crate::nav::open_page(CATEGORY_PAGE);
            }
        }
    } else if let Some(v) = rest.strip_prefix("-field=") {
        let Some(app) = window() else { return true };
        let ui = app.global::<SettingsUi>();
        let Some((k, t)) = v.split_once(':') else {
            return true;
        };
        match k {
            "0" => ui.set_webdav_uri(t.into()),
            "1" => ui.set_webdav_username(t.into()),
            "2" => ui.set_webdav_password(t.into()),
            "3" => ui.set_webdav_directory(t.into()),
            _ => {}
        }
    } else if rest == "-save" {
        save();
    } else if rest == "-backup" {
        backup();
    } else if rest == "-restore" {
        restore();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod cases {
    use super::*;

    /// 键名与默认值照设置项表（基线 `SettingBoxKey.webdav*`），与
    /// `WebDavConfig::from_settings` 读的是同一组键。
    #[test]
    fn keys_match_settings_table() {
        let s = Settings::new(HostPlatform::current());
        for k in [KEY_URI, KEY_USERNAME, KEY_PASSWORD, KEY_DIRECTORY] {
            assert!(bili_domain::settings::spec(k).is_some(), "{k}");
        }
        assert_eq!(s.string(KEY_DIRECTORY), "/");
        assert_eq!(WebDavConfig::from_settings(&s).remote_dir(), "/KiliKili");
    }

    #[test]
    fn backup_round_trips_through_import() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Settings::new(HostPlatform::current());
        assert!(s.set(KEY_URI, "https://dav.example/").is_ok());
        assert!(s.set(KEY_DIRECTORY, "/backup").is_ok());
        let creds = Credentials::default();
        let text = bili_store::backup::pretty(&bili_store::backup::export_settings(&s, &creds));
        let json: serde_json::Value = serde_json::from_str(&text)?;
        let mut out = Credentials::default();
        let (next, _) = import(&Settings::new(HostPlatform::current()), &mut out, &json)?;
        assert_eq!(next.string(KEY_URI), "https://dav.example/");
        assert_eq!(next.string(KEY_DIRECTORY), "/backup");
        Ok(())
    }
}
