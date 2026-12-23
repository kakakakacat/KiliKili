//! 设置的 JSON 形状（#610）：存储、整份导出 / 导入、恢复默认。
//!
//! 设置项表与校验规则在 `bili_domain::settings`；这里只管值和 JSON 之间的
//! 转换，文件放哪、什么时候写由宿主决定（Slint 存在宿主存储文件的
//! `settings` 键下）。
//!
//! - **存储形状**：扁平的 `{键: 值}`，各箱混在一起（键本身不重）。
//! - **导出形状**：`{"setting": {…}, "video": {…}}`，与基线
//!   `GStorage.exportAllSettings` 同形，只带存过的项；本地缓存箱不导出。
//! - **导入**：与基线 `importAllJsonSettings` 一样先清空两个箱再整份写入；
//!   认不出的键、类型不对的值跳过并列在报告里（基线会原样写进本地存储，读的时候
//!   再抛错或回退）。

use bili_domain::settings::{HostPlatform, SettingBox, SettingValue, Settings};
use serde_json::{Map, Number, Value};

/// JSON 值 → 设置值。按值本身的形状分，表里的类型由
/// [`Settings::load`] 再收一次。认不出的形状（对象、混合元素的数组、`null`）为
/// `None`。
#[must_use]
pub fn value_from_json(v: &Value) -> Option<SettingValue> {
    Some(match v {
        Value::Bool(b) => SettingValue::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => SettingValue::Int(i),
            None => SettingValue::Double(n.as_f64()?),
        },
        Value::String(s) => SettingValue::Str(s.clone()),
        Value::Array(a) => {
            if a.iter().all(Value::is_i64) {
                SettingValue::IntList(a.iter().filter_map(Value::as_i64).collect())
            } else if a.iter().all(Value::is_number) {
                SettingValue::DoubleList(a.iter().filter_map(Value::as_f64).collect())
            } else if a.iter().all(Value::is_string) {
                SettingValue::StrList(
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_owned))
                        .collect(),
                )
            } else {
                return None;
            }
        }
        Value::Null | Value::Object(_) => return None,
    })
}

/// 设置值 → JSON。非有限小数（写入时已拒绝）落成 `null`。
#[must_use]
pub fn value_to_json(v: &SettingValue) -> Value {
    let num = |d: f64| Number::from_f64(d).map_or(Value::Null, Value::Number);
    match v {
        SettingValue::Bool(b) => Value::Bool(*b),
        SettingValue::Int(i) => Value::from(*i),
        SettingValue::Double(d) => num(*d),
        SettingValue::Str(s) => Value::String(s.clone()),
        SettingValue::IntList(l) => Value::from(l.clone()),
        SettingValue::DoubleList(l) => Value::Array(l.iter().map(|d| num(*d)).collect()),
        SettingValue::StrList(l) => Value::from(l.clone()),
    }
}

/// 从存储形状读出一份设置。返回值第二项是丢掉的键。
#[must_use]
pub fn load(platform: HostPlatform, map: &Map<String, Value>) -> (Settings, Vec<String>) {
    let mut bad = Vec::new();
    let raw: Vec<(String, SettingValue)> = map
        .iter()
        .filter_map(|(k, v)| match value_from_json(v) {
            Some(v) => Some((k.clone(), v)),
            None => {
                bad.push(k.clone());
                None
            }
        })
        .collect();
    let (s, mut dropped) = Settings::load(platform, raw);
    bad.append(&mut dropped);
    (s, bad)
}

/// 存储形状：存过的全部项（含本地缓存箱）。
#[must_use]
pub fn to_map(s: &Settings) -> Map<String, Value> {
    s.iter_stored()
        .map(|(sp, v)| (sp.key.to_owned(), value_to_json(v)))
        .collect()
}

/// 导出形状（与基线备份同形）。
#[must_use]
pub fn export(s: &Settings) -> Value {
    let mut setting = Map::new();
    let mut video = Map::new();
    for (sp, v) in s.iter_stored() {
        match sp.store {
            SettingBox::Setting => setting.insert(sp.key.to_owned(), value_to_json(v)),
            SettingBox::Video => video.insert(sp.key.to_owned(), value_to_json(v)),
            SettingBox::LocalCache => None,
        };
    }
    let mut out = Map::new();
    out.insert(
        SettingBox::Setting.name().to_owned(),
        Value::Object(setting),
    );
    out.insert(SettingBox::Video.name().to_owned(), Value::Object(video));
    Value::Object(out)
}

/// 导入失败。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsImportError {
    #[error("不是设置备份：顶层应为含 setting / video 的对象")]
    NotABackup,
}

/// 导入的结果：生效的项数与跳过的键（`箱名.键`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsImportReport {
    pub applied: usize,
    pub skipped: Vec<String>,
}

/// 导入导出形状：在 `current` 上恢复默认后整份写入（本地缓存箱保留）。
///
/// 每个箱只收属于它的键；值按读取规则收（[`Settings::put_raw`]：基线导入
/// 不校验，超出设置页范围的照存照用），别的箱的键、不认识的键、类型不对或
/// 枚举越界的值跳过。
///
/// # Errors
/// 顶层不是对象，或 `setting` / `video` 都没有（或不是对象）时，`current`
/// 不变。
pub fn import(
    current: &Settings,
    backup: &Value,
) -> Result<(Settings, SettingsImportReport), SettingsImportError> {
    let obj = backup.as_object().ok_or(SettingsImportError::NotABackup)?;
    let boxes: Vec<(SettingBox, &Map<String, Value>)> = [SettingBox::Setting, SettingBox::Video]
        .into_iter()
        .filter_map(|b| Some((b, obj.get(b.name())?.as_object()?)))
        .collect();
    if boxes.is_empty() {
        return Err(SettingsImportError::NotABackup);
    }
    let mut next = current.clone();
    next.reset();
    let mut report = SettingsImportReport::default();
    for (b, map) in boxes {
        for (k, v) in map {
            let ok = bili_domain::settings::spec(k)
                .filter(|sp| sp.store == b)
                .zip(value_from_json(v))
                .is_some_and(|(sp, v)| next.put_raw(sp.key, v));
            if ok {
                report.applied += 1;
            } else {
                report.skipped.push(format!("{}.{k}", b.name()));
            }
        }
    }
    Ok((next, report))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;
    use serde_json::json;

    fn platform() -> HostPlatform {
        HostPlatform {
            mobile: false,
            touch: false,
            ios: false,
            android: false,
            tablet: true,
            debug: false,
        }
    }

    #[test]
    fn store_round_trip() {
        let mut s = Settings::new(platform());
        s.set("retryCount", 3_i64).unwrap();
        s.set("uiScale", 1.25).unwrap();
        s.set("speedsList", vec![1.0, 2.0]).unwrap();
        s.set("preferCodecs", vec!["AV1".to_owned()]).unwrap();
        s.set("historyPause", true).unwrap();
        let map = to_map(&s);
        assert_eq!(map["speedsList"], json!([1.0, 2.0]));
        let (back, dropped) = load(platform(), &map);
        assert!(dropped.is_empty());
        assert_eq!(back, s);
    }

    #[test]
    fn json_shapes_are_typed_by_the_table() {
        let map = json!({
            "uiScale": 2,              // 整数写进小数项
            "speedsList": [1, 1.5],    // 混着整数的小数列表
            "danmakuBlockType": [],    // 空列表
            "liveStream": [],          // 空列表当字符串列表
            "retryCount": "3",         // 类型不对
            "foo": {"a": 1},           // 对象
        });
        let (s, mut dropped) = load(platform(), map.as_object().unwrap());
        dropped.sort();
        assert_eq!(dropped, vec!["foo", "retryCount"]);
        assert_eq!(s.double("uiScale"), 2.0);
        assert_eq!(s.double_list("speedsList").unwrap(), vec![1.0, 1.5]);
        assert_eq!(s.str_list("liveStream").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn export_matches_baseline_shape() {
        let mut s = Settings::new(platform());
        s.set("retryCount", 3_i64).unwrap();
        s.set("playRepeat", 2_i64).unwrap();
        s.set("historyPause", true).unwrap();
        assert_eq!(
            export(&s),
            json!({"setting": {"retryCount": 3}, "video": {"playRepeat": 2}})
        );
    }

    #[test]
    fn explicit_http1_preference_survives_storage_and_backup() {
        let untouched = Settings::new(platform());
        assert_eq!(export(&untouched)["setting"].get("enableHttp2"), None);
        let mut chosen = Settings::new(platform());
        chosen.set("enableHttp2", false).unwrap();
        assert_eq!(to_map(&chosen)["enableHttp2"], json!(false));
        assert_eq!(export(&chosen)["setting"]["enableHttp2"], json!(false));
        let (disk, ignored) = load(platform(), &to_map(&chosen));
        assert!(ignored.is_empty());
        let (restored, _) = import(&untouched, &export(&chosen)).unwrap();
        assert!(!disk.bool("enableHttp2"));
        assert!(!restored.bool("enableHttp2"));
    }

    #[test]
    fn import_replaces_boxes_and_reports_skips() {
        let mut cur = Settings::new(platform());
        cur.set("retryCount", 3_i64).unwrap();
        cur.set("historyPause", true).unwrap();
        let backup = json!({
            "setting": {
                "enableHttp2": true,
                "retryDelay": 5000,       // 超出滑块，基线照存照用
                "themeMode": 9,           // 枚举越界：跳过
                "playRepeat": 1,          // 放错了箱：跳过
                "unknownKey": 1,
            },
            "video": {"playRepeat": 1},
        });
        let (next, report) = import(&cur, &backup).unwrap();
        assert_eq!(next.int("retryCount"), 2); // 先恢复默认
        assert!(next.bool("historyPause")); // 本地缓存箱保留
        assert!(next.bool("enableHttp2"));
        assert_eq!(next.int("retryDelay"), 5000);
        assert_eq!(next.int("themeMode"), 2);
        assert_eq!(next.int("playRepeat"), 1);
        assert_eq!(report.applied, 3);
        let mut skipped = report.skipped;
        skipped.sort();
        assert_eq!(
            skipped,
            vec![
                "setting.playRepeat",
                "setting.themeMode",
                "setting.unknownKey"
            ]
        );
        assert_eq!(
            import(&cur, &json!([1])),
            Err(SettingsImportError::NotABackup)
        );
        assert_eq!(
            import(&cur, &json!({"x": {}})),
            Err(SettingsImportError::NotABackup)
        );
    }
}
