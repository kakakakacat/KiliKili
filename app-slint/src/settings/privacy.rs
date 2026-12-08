//! 隐私设置（#616，对应基线 `v0.1.0:lib/pages/setting/models/privacy_settings.dart`）。
//!
//! - **黑名单管理**：进黑名单页（[`crate::blacklist::open`]，#431）。
//! - **buvid设置**：未登录身份（mid 0）与每个已登录账号各一个输入框，「随机」
//!   换一个新生成的；「确定」时非空的才写（基线 `if text.isNotEmpty`）。设备
//!   buvid 存在凭据存储里（`Session::set_device_buvid`），账号的存在账号身上。
//!   输入只留字母、数字、`-`、`_`（`bili_domain::account::buvid_input`）——基线
//!   是边输边丢，这里在「确定」时一次丢掉。
//! - **了解账号模式**：各槽位作用的接口列表（`bili_domain::account::AccountType::paths`，
//!   主账号没有专门的表，不列）。

use std::rc::Rc;

use bili_domain::account::{AccountType, buvid_input};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::item::{Item, Kind};
use super::{Dialog, render, with_state};
use crate::{SettingBuvidRow, SettingsUi};

pub fn items() -> Vec<Item> {
    vec![
        Item::new(
            "黑名单管理",
            Kind::Normal {
                tap: Some(crate::blacklist::open),
            },
        )
        .subtitle("已拉黑用户"),
        Item::new(
            "buvid设置",
            Kind::Normal {
                tap: Some(open_buvid),
            },
        ),
        Item::new(
            "了解账号模式",
            Kind::Normal {
                tap: Some(open_account_detail),
            },
        )
        .subtitle("查看各个账号模式作用的API列表"),
    ]
}

/// 「账号模式详情」的正文：每个有接口表的槽位一段，标题一行、接口一行一个。
fn account_detail() -> String {
    AccountType::ALL
        .iter()
        .filter(|t| !t.paths().is_empty())
        .map(|t| {
            format!(
                "【{}】\n{}",
                crate::accounts::slot_title(*t),
                t.paths().join("\n")
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn open_account_detail() {
    with_state(|s| {
        s.dialog = Dialog::Info {
            title: "账号模式详情",
            text: account_detail(),
        };
    });
    render();
}

/// buvid 对话框的一行要改谁：`None` 是未登录身份（设备 buvid）。
pub struct BuvidTarget {
    pub mid: Option<i64>,
    /// 打开时的值；没改的不写。
    pub original: String,
}

fn open_buvid() {
    let rows = with_state(|s| {
        let session = &s.session;
        let device = session.device_buvid();
        let creds = session.credentials();
        let mut targets = vec![BuvidTarget {
            mid: None,
            original: device.clone(),
        }];
        for mid in creds.mids() {
            // 基线 `LoginAccount.buvid` 缺省沿用未登录身份的。
            let own = creds.account(mid).and_then(|a| a.buvid);
            targets.push(BuvidTarget {
                mid: Some(mid),
                original: own.unwrap_or_else(|| device.clone()),
            });
        }
        let rows: Vec<SettingBuvidRow> = targets
            .iter()
            .map(|t| SettingBuvidRow {
                label: format!("mid: {}", t.mid.unwrap_or(0)).into(),
                text: t.original.clone().into(),
            })
            .collect();
        let model = Rc::new(VecModel::from(rows));
        s.dialog = Dialog::Buvid {
            targets,
            model: model.clone(),
        };
        if let Some(app) = s.window.upgrade() {
            app.global::<SettingsUi>()
                .set_buvid_rows(ModelRc::from(model));
        }
    });
    if rows.is_some() {
        render();
    }
}

/// 第 `k` 行点了「随机」（基线 `LoginUtils.generateBuvid`）。
pub fn random(k: usize) {
    set_row(k, &crate::session::generate_device_buvid());
}

/// 调试用：直接填第 `k` 行。
pub fn set_row(k: usize, text: &str) {
    with_state(|s| {
        if let Dialog::Buvid { model, .. } = &s.dialog
            && let Some(mut row) = model.row_data(k)
        {
            row.text = SharedString::from(text);
            model.set_row_data(k, row);
        }
    });
}

/// 「确定」：非空且改过的才写。
pub fn save(targets: &[BuvidTarget], model: &VecModel<SettingBuvidRow>) {
    let Some(session) = with_state(|s| s.session.clone()) else {
        return;
    };
    for (k, t) in targets.iter().enumerate() {
        let Some(row) = model.row_data(k) else {
            continue;
        };
        let text = buvid_input(row.text.as_str());
        if text.is_empty() || text == t.original {
            continue;
        }
        match t.mid {
            None => session.set_device_buvid(text),
            Some(mid) => session.credentials().update(|c| {
                if let Some(a) = c.accounts.iter_mut().find(|a| a.mid() == Some(mid)) {
                    a.buvid = Some(text);
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_detail_lists_slots_with_paths_only() {
        let text = account_detail();
        assert!(!text.contains("主账号"));
        assert!(text.starts_with("【记录观看】\n"));
        assert!(text.contains("【推荐】"));
        assert!(text.contains("【视频取流】"));
    }
}
