//! 应用内反馈的离线队列（#794）：提交失败时先存本地，下次启动补发。
//!
//! 一条反馈存成两样东西，放在宿主给的目录里（与本地存储同目录的
//! `feedback_queue/`）：
//! - `<client_id>.json`：[`Entry`]，里面是序列化好的载荷与入队时间；
//! - `<client_id>.img`：截图的拷贝（有截图时）。原图可能在临时目录里，
//!   下次启动就没了，所以入队时拷一份。
//!
//! 补发靠服务端按 `client_id` 去重：上次其实已经到了、只是响应没收到，
//! 再发一次拿到的是同一个编号，不会多出一条。
//!
//! 上限：最多存 [`MAX_ITEMS`] 条，超出丢最旧的；存了超过 [`MAX_AGE_SECS`]
//! 的丢掉（一个月前的反馈多半已经不相关，也不该无限占用户的空间）。

use std::io;
use std::path::{Path, PathBuf};

use bili_domain::feedback::is_hex_id;
use serde::{Deserialize, Serialize};

/// 队列目录名（放在本地存储同目录下）。
pub const DIR_NAME: &str = "feedback_queue";
/// 最多存几条。
pub const MAX_ITEMS: usize = 20;
/// 存多久，秒（30 天）。
pub const MAX_AGE_SECS: i64 = 30 * 24 * 3600;

/// 队列里的一条。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub client_id: String,
    /// 序列化好的载荷（`bili_api::feedback::payload_json`）。
    pub payload: String,
    /// 入队时间，Unix 秒。
    pub queued_at: i64,
    /// 有没有截图（文件是同名的 `.img`）。
    pub has_screenshot: bool,
}

/// 读出来的一条，带截图的路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub entry: Entry,
    pub screenshot: Option<PathBuf>,
}

/// 队列。
#[derive(Debug, Clone)]
pub struct Queue {
    dir: PathBuf,
}

impl Queue {
    #[must_use]
    pub const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn json_path(&self, client_id: &str) -> PathBuf {
        self.dir.join(format!("{client_id}.json"))
    }

    fn image_path(&self, client_id: &str) -> PathBuf {
        self.dir.join(format!("{client_id}.img"))
    }

    /// 存一条。同一个 `client_id` 再存会覆盖。存完按上限裁掉最旧的。
    ///
    /// # Errors
    /// `client_id` 格式不对（防止拼出目录外的路径），或读写文件失败。
    pub fn enqueue(
        &self,
        client_id: &str,
        payload: String,
        screenshot: Option<&Path>,
        now: i64,
    ) -> io::Result<()> {
        if !is_hex_id(client_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "client_id 格式不对",
            ));
        }
        std::fs::create_dir_all(&self.dir)?;
        let has_screenshot = match screenshot {
            Some(src) => {
                std::fs::copy(src, self.image_path(client_id))?;
                true
            }
            None => {
                let _ = std::fs::remove_file(self.image_path(client_id));
                false
            }
        };
        let entry = Entry {
            client_id: client_id.to_owned(),
            payload,
            queued_at: now,
            has_screenshot,
        };
        let bytes = serde_json::to_vec(&entry).map_err(io::Error::other)?;
        crate::file::write_atomic(&self.json_path(client_id), &bytes)?;
        self.prune(now);
        Ok(())
    }

    /// 等着补发的，最旧的在前。读不出的、过期的、超出上限的顺手删掉。
    #[must_use]
    pub fn pending(&self, now: i64) -> Vec<Pending> {
        self.prune(now);
        self.read_all()
            .into_iter()
            .map(|entry| {
                let screenshot = entry
                    .has_screenshot
                    .then(|| self.image_path(&entry.client_id))
                    .filter(|p| p.is_file());
                Pending { entry, screenshot }
            })
            .collect()
    }

    /// 删掉一条（补发成功或服务端拒收后）。
    pub fn remove(&self, client_id: &str) {
        if !is_hex_id(client_id) {
            return;
        }
        let _ = std::fs::remove_file(self.json_path(client_id));
        let _ = std::fs::remove_file(self.image_path(client_id));
    }

    /// 读全部能读的，最旧的在前；读不出的文件直接删掉。
    fn read_all(&self) -> Vec<Entry> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut entries: Vec<Entry> = dir
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| {
                let parsed = std::fs::read(&p)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Entry>(&b).ok())
                    .filter(|e| {
                        is_hex_id(&e.client_id)
                            && p.file_stem().is_some_and(|s| s == e.client_id.as_str())
                    });
                if parsed.is_none() {
                    let _ = std::fs::remove_file(&p);
                }
                parsed
            })
            .collect();
        entries.sort_by(|a, b| {
            a.queued_at
                .cmp(&b.queued_at)
                .then_with(|| a.client_id.cmp(&b.client_id))
        });
        entries
    }

    /// 删过期的与超出上限的（丢最旧的），以及没有对应 `.json` 的截图。
    fn prune(&self, now: i64) {
        let entries = self.read_all();
        let keep_from = entries.len().saturating_sub(MAX_ITEMS);
        let mut kept = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            if i < keep_from || now.saturating_sub(e.queued_at) > MAX_AGE_SECS {
                self.remove(&e.client_id);
            } else {
                kept.push(e.client_id.as_str());
            }
        }
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for p in dir.filter_map(Result::ok).map(|e| e.path()) {
            let orphan = p.extension().is_some_and(|x| x == "img")
                && !p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| kept.contains(&s));
            if orphan {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn queue(name: &str) -> Queue {
        let dir =
            std::env::temp_dir().join(format!("kk-feedback-queue-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Queue::new(dir)
    }

    fn id(n: u8) -> String {
        bili_domain::feedback::hex_id([n; 16])
    }

    #[test]
    fn enqueue_pending_remove() {
        let q = queue("basic");
        assert!(q.pending(0).is_empty(), "目录不存在时为空");
        let shot = q.dir().with_extension("png");
        std::fs::write(&shot, b"png").unwrap();
        q.enqueue(&id(2), "{\"b\":1}".to_owned(), Some(&shot), 20)
            .unwrap();
        q.enqueue(&id(1), "{\"a\":1}".to_owned(), None, 10).unwrap();
        let p = q.pending(30);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].entry.client_id, id(1), "最旧的在前");
        assert_eq!(p[0].screenshot, None);
        let img = p[1].screenshot.clone().expect("有截图");
        assert_eq!(std::fs::read(&img).unwrap(), b"png");
        q.remove(&id(2));
        assert!(!img.exists(), "截图跟着删");
        assert_eq!(q.pending(30).len(), 1);
        let _ = std::fs::remove_file(shot);
        let _ = std::fs::remove_dir_all(q.dir());
    }

    #[test]
    fn rejects_bad_client_id() {
        let q = queue("bad-id");
        let err = q
            .enqueue("../../etc/passwd", String::new(), None, 0)
            .expect_err("拒收");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn prunes_old_and_overflow_and_garbage() {
        let q = queue("prune");
        q.enqueue(&id(0), String::new(), None, 0).unwrap();
        for n in 1..=u8::try_from(MAX_ITEMS).unwrap() {
            q.enqueue(&id(n), String::new(), None, MAX_AGE_SECS + i64::from(n))
                .unwrap();
        }
        std::fs::write(q.dir().join("junk.json"), b"not json").unwrap();
        std::fs::write(q.dir().join(format!("{}.img", id(99))), b"x").unwrap();
        let now = MAX_AGE_SECS + 100;
        let p = q.pending(now);
        assert_eq!(p.len(), MAX_ITEMS);
        assert_eq!(p[0].entry.client_id, id(1), "超出上限丢最旧的");
        assert!(!q.dir().join("junk.json").exists(), "坏文件删掉");
        assert!(
            !q.dir().join(format!("{}.img", id(99))).exists(),
            "孤儿截图删掉"
        );
        let later = now + MAX_AGE_SECS;
        assert!(q.pending(later).is_empty(), "过期的丢掉");
        let _ = std::fs::remove_dir_all(q.dir());
    }
}
