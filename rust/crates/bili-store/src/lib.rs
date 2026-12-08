//! 凭据与设备标识的本地持久化（#407，EPIC #350 模块 4，决策见 ADR-005）。
//!
//! 两个宿主共用：格式、校验、从 Flutter 导出文件导入、原子落盘与坏文件留底
//! 都在这里；宿主只决定文件放在哪（平台目录）和什么时候读写。
//!
//! - [`credentials`]：内存里的值（多账号 + 槽位 + 匿名 buvid）与磁盘格式
//!   （带 `schema_version` 的 JSON）。
//! - [`import`]：读 Flutter `config_archive` 导出的 `account.json` /
//!   `setting.json`，全部校验通过才生效、可重复执行。
//! - [`file`]：文件读写——整份原子落盘、读坏不阻塞启动、导入前备份。
//! - [`error_log`]：错误日志的行格式、读取解析、清空、大小上限与报告文本（#614）。
//! - [`settings`]：设置的 JSON 形状、整份导出 / 导入与恢复默认（#610；设置项表
//!   与校验规则在 `bili_domain::settings`，文件由宿主存）。
//! - [`cache_files`]：缓存目录的大小统计与清除（#611，规则在 `bili_core::cache_rules`）。
//! - [`backup`]：关于页的设置 / 登录信息单项导入导出、两档重置、WebDAV 备份
//!   用的设置 JSON（#613）。
//! - [`archive`]：全部数据归档（zip）的导出与导入（#613）。
//! - [`hive`] / [`flutter_hive`]：读 Flutter 0.1.0 的 Hive 盒子文件，首次启动把
//!   登录态、设置与本地数据迁进 Rust 存储（#451）。
//! - [`download`]：离线缓存的 `entry.json` / `index.json` 格式与目录读写（#643；
//!   分组、排序、搜索等规则在 `bili_domain::download`）。
//!
//! 账号模型与槽位规则本身在 `bili_domain::account`（#406），这里不重复。

pub mod archive;
pub mod backup;
pub mod cache_files;
pub mod credentials;
pub mod download;
pub mod error_log;
pub mod file;
pub mod flutter_hive;
pub mod hive;
pub mod import;
pub mod settings;

pub use credentials::{AnonymousIds, Credentials, FormatError, SCHEMA_VERSION};
pub use file::{CredentialFile, ImportFileError, LoadOutcome};
pub use import::{ImportError, ImportReport};
