//! Hive CE 盒子文件（`<盒名>.hive`）的只读解析（#451）。
//!
//! 只为把 Flutter 0.1.0 留下的数据搬进 Rust 存储；**不写** Hive。格式照
//! `hive_ce` 2.23（`pubspec.lock` 锁定的版本）的 `BinaryReaderImpl`：
//!
//! - 文件是一串帧，后写的帧覆盖先写的同键帧；只有键、没有值的帧是删除。
//! - 帧：`u32 帧长`（含自身与 CRC）+ 键 + 值 + `u32 CRC32`（覆盖帧长到值）。
//! - 键：`0` + `u32`（整数键），或 `1` + `u8 长度` + UTF-8（字符串键）。
//! - 值：一个类型号字节（`21` 表示后面跟 `u16` 扩展类型号）加内容。整数按
//!   **`f64`** 存，字符串与各种列表是 `u32 长度` + 内容。
//! - 自定义适配器的类型号 = 适配器 `typeId` + 32。本应用注册过的见
//!   [`adapter`]。
//!
//! 与 Hive 自己读盒子的差别（都是更宽松、不会读错的方向）：
//!
//! - **坏帧之后不再读**：帧长不够、CRC 不对时，Hive 把文件截断在那里、丢掉
//!   后面的帧；这里同样停下，只是不改文件，并在 [`HiveBox::truncated`] 记一笔。
//! - **单个值解不开只丢这一个键**：Hive 遇到没注册的类型号会让整个盒子打不
//!   开；帧的边界是已知的，这里跳过这一帧、把键记进 [`HiveBox::unreadable`]。

use std::collections::BTreeMap;

/// 本应用注册过的自定义适配器（`GStorage.regAdapter`），值是写进文件的
/// 类型号（`typeId + 32`）。
pub mod adapter {
    /// `Owner`（`@HiveType(typeId: 3)`，生成式适配器）。
    pub const OWNER: u32 = 3 + 32;
    /// `BiliCookieJarAdapter`（typeId 8）：`writeMap({name: value})`。
    pub const COOKIE_JAR: u32 = 8 + 32;
    /// `LoginAccountAdapter`（typeId 9）：字段数 + （字段号, 值）。
    pub const LOGIN_ACCOUNT: u32 = 9 + 32;
    /// `AccountTypeAdapter`（typeId 10）：一个字节的枚举下标。
    pub const ACCOUNT_TYPE: u32 = 10 + 32;
    /// `SetIntAdapter`（typeId 11）：`writeIntList`。
    pub const SET_INT: u32 = 11 + 32;
    /// `RuleFilterAdapter`（typeId 12）：三个 `writeStringList`。
    pub const RULE_FILTER: u32 = 12 + 32;
}

/// Hive 内置的类型号（`FrameValueType`）。
mod ty {
    pub const NULL: u32 = 0;
    pub const INT: u32 = 1;
    pub const DOUBLE: u32 = 2;
    pub const BOOL: u32 = 3;
    pub const STRING: u32 = 4;
    pub const BYTE_LIST: u32 = 5;
    pub const INT_LIST: u32 = 6;
    pub const DOUBLE_LIST: u32 = 7;
    pub const BOOL_LIST: u32 = 8;
    pub const STRING_LIST: u32 = 9;
    pub const LIST: u32 = 10;
    pub const MAP: u32 = 11;
    pub const HIVE_LIST: u32 = 12;
    pub const INT_SET: u32 = 13;
    pub const DOUBLE_SET: u32 = 14;
    pub const STRING_SET: u32 = 15;
    pub const DATE_TIME: u32 = 16;
    pub const BIG_INT: u32 = 17;
    pub const DATE_TIME_TZ: u32 = 18;
    pub const SET: u32 = 19;
    pub const DURATION: u32 = 20;
    pub const EXTENSION: u32 = 21;
}

/// 值嵌套的上限：防构造出来的文件把栈打爆。正常数据最多三四层。
const MAX_DEPTH: u32 = 64;

/// 盒子的键。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HiveKey {
    Int(u32),
    Str(String),
}

impl HiveKey {
    /// 字符串键的内容；整数键为 `None`。
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            Self::Int(_) => None,
        }
    }
}

impl std::fmt::Display for HiveKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int(i) => write!(f, "{i}"),
            Self::Str(s) => f.write_str(s),
        }
    }
}

/// 解出来的值。集合（`Set`）按列表给出，元素顺序同文件。
#[derive(Debug, Clone, PartialEq)]
pub enum HiveValue {
    Null,
    Int(i64),
    Double(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
    IntList(Vec<i64>),
    DoubleList(Vec<f64>),
    BoolList(Vec<bool>),
    StrList(Vec<String>),
    List(Vec<HiveValue>),
    Map(Vec<(HiveValue, HiveValue)>),
    /// 带字段号的对象（生成式适配器、`LoginAccount`）：`(字段号, 值)`。
    Object {
        type_id: u32,
        fields: Vec<(u8, HiveValue)>,
    },
    /// 一个字节的枚举（`AccountType`）。
    Enum {
        type_id: u32,
        index: u8,
    },
    /// 弹幕屏蔽规则（`RuleFilter`）。
    RuleFilter {
        keywords: Vec<String>,
        patterns: Vec<String>,
        users: Vec<String>,
    },
    /// `DateTime`：自纪元起的毫秒（带时区的那种含小数微秒）。
    DateTime(f64),
    BigInt(String),
    /// `Duration`：毫秒。
    Duration(f64),
    /// `HiveList`（指向别的盒子的引用），本应用没用到，不展开。
    HiveList,
}

impl HiveValue {
    /// Dart `int` 的读法：整数照用，小数不算。
    #[must_use]
    pub const fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// 字符串列表（`List<String>` 存成的两种形状都认）。
    #[must_use]
    pub fn as_str_list(&self) -> Option<Vec<String>> {
        match self {
            Self::StrList(l) => Some(l.clone()),
            Self::List(l) => l.iter().map(|v| v.as_str().map(str::to_owned)).collect(),
            _ => None,
        }
    }

    /// 整数列表（`List<int>` / `Set<int>` 存成的几种形状都认）。
    #[must_use]
    pub fn as_int_list(&self) -> Option<Vec<i64>> {
        match self {
            Self::IntList(l) => Some(l.clone()),
            Self::List(l) => l.iter().map(Self::as_int).collect(),
            _ => None,
        }
    }
}

/// 一个盒子读出来的内容。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HiveBox {
    /// 最终生效的键值（后写覆盖先写、删除帧去掉键）。
    pub entries: BTreeMap<HiveKey, HiveValue>,
    /// 活跃键的插入顺序。Flutter 的 `Box.values` 按这个顺序遍历账号，后一个
    /// 账号会覆盖前一个占用的槽位；按键排序会改变原来的登录状态。
    pub order: Vec<HiveKey>,
    /// 值解不开的键（类型号不认识、内容不完整），附原因。后面若有同键的好帧
    /// 覆盖，会从这里去掉。
    pub unreadable: BTreeMap<HiveKey, String>,
    /// 读到坏帧（帧长不够、CRC 不对）提前停下。Hive 自己打开时也会丢掉坏帧
    /// 之后的内容。
    pub truncated: bool,
}

impl HiveBox {
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&HiveValue> {
        self.entries.get(&HiveKey::Str(key.to_owned()))
    }
}

/// 解析整个盒子文件。不会失败：读不下去的地方停下并记在结果里。
#[must_use]
pub fn parse_box(bytes: &[u8]) -> HiveBox {
    let mut out = HiveBox::default();
    let mut offset = 0usize;
    while offset < bytes.len() {
        let rest = &bytes[offset..];
        let Some(len) = rest.get(..4).map(le_u32) else {
            out.truncated = true;
            break;
        };
        let len = len as usize;
        if len < 8 || len > rest.len() {
            out.truncated = true;
            break;
        }
        let frame = &rest[..len];
        let stored_crc = le_u32(&frame[len - 4..]);
        if crc32(&frame[..len - 4]) != stored_crc {
            out.truncated = true;
            break;
        }
        offset += len;
        let mut r = Reader::new(&frame[4..len - 4]);
        let Ok(key) = r.key() else {
            // 键都解不开，这一帧无从归属；帧边界是对的，接着读下一帧。
            continue;
        };
        if r.remaining() == 0 {
            out.entries.remove(&key);
            out.unreadable.remove(&key);
            out.order.retain(|k| k != &key);
            continue;
        }
        match r.value(0) {
            Ok(v) => {
                out.unreadable.remove(&key);
                if !out.entries.contains_key(&key) {
                    out.order.push(key.clone());
                }
                out.entries.insert(key, v);
            }
            Err(e) => {
                out.entries.remove(&key);
                out.unreadable.insert(key, e);
                out.order.retain(|k| k != &key);
            }
        }
    }
    out
}

fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// CRC-32（IEEE，多项式 `0xEDB88320`），与 `hive_ce` 的 `Crc32.compute` 在
/// 不加密（初值 0）时一致。
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xEDB8_8320
            };
        }
    }
    !crc
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

type R<T> = Result<T, String>;

impl<'a> Reader<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    const fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        if n > self.remaining() {
            return Err("内容不完整".to_owned());
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn byte(&mut self) -> R<u8> {
        Ok(self.take(1)?[0])
    }

    fn word(&mut self) -> R<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> R<u32> {
        Ok(le_u32(self.take(4)?))
    }

    fn f64(&mut self) -> R<f64> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }

    /// Dart `double.toInt()`：截断；NaN / 无穷在 Dart 里会抛。
    fn int(&mut self) -> R<i64> {
        let d = self.f64()?;
        dart_to_int(d).ok_or_else(|| "整数不是有限值".to_owned())
    }

    fn utf8(&mut self, n: usize) -> R<String> {
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| "字符串不是合法的 UTF-8".to_owned())
    }

    /// 读一个 `u32` 长度，并按每个元素至少 `min` 字节核对剩余长度，防止伪造的
    /// 长度让分配失控。
    fn count(&mut self, min: usize) -> R<usize> {
        let n = self.u32()? as usize;
        if n.saturating_mul(min) > self.remaining() {
            return Err("长度超出内容".to_owned());
        }
        Ok(n)
    }

    fn string(&mut self) -> R<String> {
        let n = self.count(1)?;
        self.utf8(n)
    }

    fn string_list(&mut self) -> R<Vec<String>> {
        let n = self.count(4)?;
        (0..n).map(|_| self.string()).collect()
    }

    fn int_list(&mut self) -> R<Vec<i64>> {
        let n = self.count(8)?;
        (0..n).map(|_| self.int()).collect()
    }

    fn double_list(&mut self) -> R<Vec<f64>> {
        let n = self.count(8)?;
        (0..n).map(|_| self.f64()).collect()
    }

    fn key(&mut self) -> R<HiveKey> {
        match self.byte()? {
            0 => Ok(HiveKey::Int(self.u32()?)),
            1 => {
                let n = usize::from(self.byte()?);
                Ok(HiveKey::Str(self.utf8(n)?))
            }
            _ => Err("键的类型不认识".to_owned()),
        }
    }

    fn type_id(&mut self) -> R<u32> {
        let t = u32::from(self.byte()?);
        if t == ty::EXTENSION {
            Ok(u32::from(self.word()?))
        } else {
            Ok(t)
        }
    }

    fn list(&mut self, depth: u32) -> R<Vec<HiveValue>> {
        let n = self.count(1)?;
        (0..n).map(|_| self.value(depth + 1)).collect()
    }

    /// 生成式适配器的写法：字段数，再逐个（字段号, 带类型号的值）。
    fn fields(&mut self, depth: u32) -> R<Vec<(u8, HiveValue)>> {
        let n = self.byte()?;
        (0..n)
            .map(|_| Ok((self.byte()?, self.value(depth + 1)?)))
            .collect()
    }

    fn value(&mut self, depth: u32) -> R<HiveValue> {
        if depth > MAX_DEPTH {
            return Err("嵌套过深".to_owned());
        }
        let t = self.type_id()?;
        Ok(match t {
            ty::NULL => HiveValue::Null,
            ty::INT => HiveValue::Int(self.int()?),
            ty::DOUBLE => HiveValue::Double(self.f64()?),
            ty::BOOL => HiveValue::Bool(self.byte()? > 0),
            ty::STRING => HiveValue::Str(self.string()?),
            ty::BYTE_LIST => {
                let n = self.count(1)?;
                HiveValue::Bytes(self.take(n)?.to_vec())
            }
            ty::INT_LIST | ty::INT_SET | adapter::SET_INT => HiveValue::IntList(self.int_list()?),
            ty::DOUBLE_LIST | ty::DOUBLE_SET => HiveValue::DoubleList(self.double_list()?),
            ty::BOOL_LIST => {
                let n = self.count(1)?;
                HiveValue::BoolList(self.take(n)?.iter().map(|b| *b > 0).collect())
            }
            ty::STRING_LIST | ty::STRING_SET => HiveValue::StrList(self.string_list()?),
            ty::LIST | ty::SET => HiveValue::List(self.list(depth)?),
            ty::MAP | adapter::COOKIE_JAR => {
                let n = self.count(2)?;
                let mut m = Vec::with_capacity(n);
                for _ in 0..n {
                    let k = self.value(depth + 1)?;
                    let v = self.value(depth + 1)?;
                    m.push((k, v));
                }
                HiveValue::Map(m)
            }
            ty::HIVE_LIST => {
                let n = self.count(1)?;
                let name = usize::from(self.byte()?);
                self.take(name)?;
                for _ in 0..n {
                    self.key()?;
                }
                HiveValue::HiveList
            }
            ty::DATE_TIME => HiveValue::DateTime(self.f64()?),
            ty::DATE_TIME_TZ => {
                let ms = self.f64()?;
                self.byte()?;
                HiveValue::DateTime(ms)
            }
            ty::BIG_INT => {
                let n = usize::from(self.byte()?);
                HiveValue::BigInt(self.utf8(n)?)
            }
            ty::DURATION => HiveValue::Duration(self.f64()?),
            adapter::OWNER | adapter::LOGIN_ACCOUNT => HiveValue::Object {
                type_id: t,
                fields: self.fields(depth)?,
            },
            adapter::ACCOUNT_TYPE => HiveValue::Enum {
                type_id: t,
                index: self.byte()?,
            },
            adapter::RULE_FILTER => HiveValue::RuleFilter {
                keywords: self.string_list()?,
                patterns: self.string_list()?,
                users: self.string_list()?,
            },
            other => return Err(format!("类型号 {other} 不认识")),
        })
    }
}

/// Dart `double.toInt()`：向零截断，超出 64 位时取边界（Dart 原生平台的
/// 行为），NaN / 无穷不可转。
#[allow(clippy::cast_possible_truncation)]
fn dart_to_int(d: f64) -> Option<i64> {
    d.is_finite().then(|| d.trunc() as i64)
}

/// 按 `hive_ce` 的写法编码（测试与 fixture 生成用）。只覆盖解析认得的类型。
#[cfg(test)]
pub(crate) mod encode {
    use super::{HiveKey, HiveValue, adapter, crc32, ty};

    fn type_id(out: &mut Vec<u8>, t: u32) {
        if t < 256 {
            out.push(u8::try_from(t).unwrap_or(0));
        } else {
            out.push(21);
            out.extend_from_slice(&u16::try_from(t).unwrap_or(0).to_le_bytes());
        }
    }

    fn len(out: &mut Vec<u8>, n: usize) {
        out.extend_from_slice(&u32::try_from(n).unwrap_or(0).to_le_bytes());
    }

    fn string(out: &mut Vec<u8>, s: &str) {
        len(out, s.len());
        out.extend_from_slice(s.as_bytes());
    }

    #[allow(clippy::cast_precision_loss)]
    fn int(out: &mut Vec<u8>, i: i64) {
        out.extend_from_slice(&(i as f64).to_le_bytes());
    }

    pub fn value(out: &mut Vec<u8>, v: &HiveValue) {
        match v {
            HiveValue::Null => type_id(out, ty::NULL),
            HiveValue::Int(i) => {
                type_id(out, ty::INT);
                int(out, *i);
            }
            HiveValue::Double(d) => {
                type_id(out, ty::DOUBLE);
                out.extend_from_slice(&d.to_le_bytes());
            }
            HiveValue::Bool(b) => {
                type_id(out, ty::BOOL);
                out.push(u8::from(*b));
            }
            HiveValue::Str(s) => {
                type_id(out, ty::STRING);
                string(out, s);
            }
            HiveValue::Bytes(b) => {
                type_id(out, ty::BYTE_LIST);
                len(out, b.len());
                out.extend_from_slice(b);
            }
            HiveValue::IntList(l) => {
                type_id(out, ty::INT_LIST);
                len(out, l.len());
                for i in l {
                    int(out, *i);
                }
            }
            HiveValue::DoubleList(l) => {
                type_id(out, ty::DOUBLE_LIST);
                len(out, l.len());
                for d in l {
                    out.extend_from_slice(&d.to_le_bytes());
                }
            }
            HiveValue::BoolList(l) => {
                type_id(out, ty::BOOL_LIST);
                len(out, l.len());
                out.extend(l.iter().map(|b| u8::from(*b)));
            }
            HiveValue::StrList(l) => {
                type_id(out, ty::STRING_LIST);
                len(out, l.len());
                for s in l {
                    string(out, s);
                }
            }
            HiveValue::List(l) => {
                type_id(out, ty::LIST);
                len(out, l.len());
                for v in l {
                    value(out, v);
                }
            }
            HiveValue::Map(m) => {
                type_id(out, ty::MAP);
                len(out, m.len());
                for (k, v) in m {
                    value(out, k);
                    value(out, v);
                }
            }
            HiveValue::Object { type_id: t, fields } => {
                type_id(out, *t);
                out.push(u8::try_from(fields.len()).unwrap_or(0));
                for (i, v) in fields {
                    out.push(*i);
                    value(out, v);
                }
            }
            HiveValue::Enum { type_id: t, index } => {
                type_id(out, *t);
                out.push(*index);
            }
            HiveValue::RuleFilter {
                keywords,
                patterns,
                users,
            } => {
                type_id(out, adapter::RULE_FILTER);
                for l in [keywords, patterns, users] {
                    len(out, l.len());
                    for s in l {
                        string(out, s);
                    }
                }
            }
            HiveValue::DateTime(ms) => {
                type_id(out, ty::DATE_TIME);
                out.extend_from_slice(&ms.to_le_bytes());
            }
            HiveValue::BigInt(s) => {
                type_id(out, ty::BIG_INT);
                out.push(u8::try_from(s.len()).unwrap_or(0));
                out.extend_from_slice(s.as_bytes());
            }
            HiveValue::Duration(ms) => {
                type_id(out, ty::DURATION);
                out.extend_from_slice(&ms.to_le_bytes());
            }
            HiveValue::HiveList => {
                type_id(out, ty::HIVE_LIST);
                len(out, 0);
                out.push(0);
            }
        }
    }

    /// 一帧；`v` 为 `None` 时是删除帧。
    pub fn frame(key: &HiveKey, v: Option<&HiveValue>) -> Vec<u8> {
        let mut body = Vec::new();
        match key {
            HiveKey::Int(i) => {
                body.push(0);
                body.extend_from_slice(&i.to_le_bytes());
            }
            HiveKey::Str(s) => {
                body.push(1);
                body.push(u8::try_from(s.len()).unwrap_or(0));
                body.extend_from_slice(s.as_bytes());
            }
        }
        if let Some(v) = v {
            value(&mut body, v);
        }
        let total = u32::try_from(body.len() + 8).unwrap_or(0);
        let mut out = total.to_le_bytes().to_vec();
        out.extend_from_slice(&body);
        let crc = crc32(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    pub fn put(out: &mut Vec<u8>, key: &str, v: &HiveValue) {
        out.extend(frame(&HiveKey::Str(key.to_owned()), Some(v)));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::encode::{frame, put};
    use super::*;

    fn s(v: &str) -> HiveValue {
        HiveValue::Str(v.to_owned())
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn later_frames_win_and_delete_frames_remove() {
        let mut f = Vec::new();
        put(&mut f, "a", &HiveValue::Int(1));
        put(&mut f, "b", &s("x"));
        put(&mut f, "a", &HiveValue::Int(2));
        f.extend(frame(&HiveKey::Str("b".to_owned()), None));
        f.extend(frame(&HiveKey::Int(7), Some(&HiveValue::Bool(true))));
        let b = parse_box(&f);
        assert!(!b.truncated);
        assert_eq!(b.get("a"), Some(&HiveValue::Int(2)));
        assert_eq!(b.get("b"), None);
        assert_eq!(
            b.entries.get(&HiveKey::Int(7)),
            Some(&HiveValue::Bool(true))
        );
    }

    #[test]
    fn every_value_shape_round_trips() {
        let values = [
            HiveValue::Null,
            HiveValue::Int(-42),
            HiveValue::Double(1.5),
            HiveValue::Bool(false),
            s("中文"),
            HiveValue::Bytes(vec![1, 2, 3]),
            HiveValue::IntList(vec![1, 2]),
            HiveValue::DoubleList(vec![0.5]),
            HiveValue::BoolList(vec![true, false]),
            HiveValue::StrList(vec!["a".to_owned()]),
            HiveValue::List(vec![HiveValue::Int(1), s("b")]),
            HiveValue::Map(vec![(s("k"), HiveValue::Int(3))]),
            HiveValue::Object {
                type_id: adapter::OWNER,
                fields: vec![(0, HiveValue::Int(1)), (1, s("n"))],
            },
            HiveValue::Enum {
                type_id: adapter::ACCOUNT_TYPE,
                index: 2,
            },
            HiveValue::RuleFilter {
                keywords: vec!["k".to_owned()],
                patterns: vec!["p".to_owned()],
                users: vec!["u".to_owned()],
            },
            HiveValue::DateTime(1000.0),
            HiveValue::BigInt("123".to_owned()),
            HiveValue::Duration(5.0),
            HiveValue::HiveList,
        ];
        let mut f = Vec::new();
        for (i, v) in values.iter().enumerate() {
            put(&mut f, &format!("k{i}"), v);
        }
        let b = parse_box(&f);
        for (i, v) in values.iter().enumerate() {
            assert_eq!(b.get(&format!("k{i}")), Some(v), "第 {i} 个");
        }
    }

    #[test]
    fn a_bad_crc_stops_reading_like_hive_does() {
        let mut f = Vec::new();
        put(&mut f, "a", &HiveValue::Int(1));
        let mut bad = frame(&HiveKey::Str("b".to_owned()), Some(&HiveValue::Int(2)));
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        f.extend(bad);
        put(&mut f, "c", &HiveValue::Int(3));
        let b = parse_box(&f);
        assert!(b.truncated);
        assert_eq!(b.get("a"), Some(&HiveValue::Int(1)));
        assert_eq!(b.get("b"), None);
        assert_eq!(b.get("c"), None);
    }

    #[test]
    fn a_truncated_tail_keeps_what_came_before() {
        let mut f = Vec::new();
        put(&mut f, "a", &HiveValue::Int(1));
        let tail = frame(&HiveKey::Str("b".to_owned()), Some(&s("long value")));
        f.extend_from_slice(&tail[..tail.len() - 3]);
        let b = parse_box(&f);
        assert!(b.truncated);
        assert_eq!(b.entries.len(), 1);
    }

    #[test]
    fn an_unknown_type_only_loses_that_key() {
        let mut f = Vec::new();
        // 类型号 99（+32 之前是 67，本应用没注册过）。
        let mut body = vec![1, 1, b'x', 99];
        body.extend_from_slice(&[0, 0, 0]);
        let total = u32::try_from(body.len() + 8).unwrap();
        let mut fr = total.to_le_bytes().to_vec();
        fr.extend_from_slice(&body);
        let crc = crc32(&fr);
        fr.extend_from_slice(&crc.to_le_bytes());
        f.extend(fr);
        put(&mut f, "y", &HiveValue::Int(1));
        let b = parse_box(&f);
        assert!(!b.truncated);
        assert!(b.unreadable.contains_key(&HiveKey::Str("x".to_owned())));
        assert_eq!(b.get("y"), Some(&HiveValue::Int(1)));
    }

    #[test]
    fn forged_lengths_do_not_allocate_wildly() {
        let mut body = vec![1, 1, b'x', 6];
        body.extend_from_slice(&u32::MAX.to_le_bytes());
        let total = u32::try_from(body.len() + 8).unwrap();
        let mut fr = total.to_le_bytes().to_vec();
        fr.extend_from_slice(&body);
        let crc = crc32(&fr);
        fr.extend_from_slice(&crc.to_le_bytes());
        let b = parse_box(&fr);
        assert_eq!(b.entries.len(), 0);
        assert_eq!(b.unreadable.len(), 1);
    }

    #[test]
    fn extended_type_ids_are_read() {
        // 21 + u16：扩展类型号写 1 就是 int。
        let mut body = vec![1, 1, b'x', 21, 1, 0];
        body.extend_from_slice(&3.0f64.to_le_bytes());
        let total = u32::try_from(body.len() + 8).unwrap();
        let mut fr = total.to_le_bytes().to_vec();
        fr.extend_from_slice(&body);
        let crc = crc32(&fr);
        fr.extend_from_slice(&crc.to_le_bytes());
        assert_eq!(parse_box(&fr).get("x"), Some(&HiveValue::Int(3)));
    }
}
