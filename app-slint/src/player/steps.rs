//! 调试（`KK_PLAY_STEPS`，#639）：配合 `KK_PLAY`，在开播页打开后按时间点依次
//! 执行播放器操作，让「播放中切超分档 / 切清晰度 / 切分 P / 进出全屏后档位
//! 是否仍生效」这类验证不依赖人工点测（Linux 实机验超分时加；其他平台同样
//! 能用）。
//!
//! 写法：`毫秒:动作`，多步用逗号隔开，毫秒从打开播放页算起。动作：
//!
//! - `upscale=n`：选超分菜单第 n 档（0 关闭、1 轻度、2 标准、3 增强）；
//! - `quality=n`：选清晰度菜单第 n 项；
//! - `cid=<cid>`：换到同一稿件的另一个分 P；
//! - `full`：切播放器全屏（再写一次退出）；
//! - `pause`：暂停 / 继续；
//! - `probe=<路径>`：下一帧读回窗口 framebuffer 写成 PNG（同 `KK_PLAYER_PROBE`），
//!   并打印此刻的档位、视频与播放区尺寸、已交给 mpv 的超分处理。
//!
//! 例：`KK_PLAY_STEPS=8000:upscale=3,10000:pause,11000:probe=/tmp/a.png`。
//!
//! 刻意按墙钟而不是播放进度排：切清晰度、换分 P 后进度会从头报，按进度排的
//! 步骤会被重复触发或永远等不到。

use std::time::Duration;

/// 一步操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    Upscale(usize),
    Quality(usize),
    Cid(i64),
    Fullscreen,
    Pause,
    Probe(String),
}

/// 解析 `KK_PLAY_STEPS`；认不出的步骤打一行警告后跳过，不让整串作废。
pub(super) fn parse(spec: &str) -> Vec<(u64, Step)> {
    spec.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|item| {
            let step = parse_one(item);
            if step.is_none() {
                eprintln!("[player] KK_PLAY_STEPS 认不出这一步，跳过：{item}");
            }
            step
        })
        .collect()
}

fn parse_one(item: &str) -> Option<(u64, Step)> {
    let (at, action) = item.split_once(':')?;
    let at = at.trim().parse().ok()?;
    let (name, arg) = match action.split_once('=') {
        Some((n, a)) => (n.trim(), Some(a.trim())),
        None => (action.trim(), None),
    };
    let step = match (name, arg) {
        ("upscale", Some(a)) => Step::Upscale(a.parse().ok()?),
        ("quality", Some(a)) => Step::Quality(a.parse().ok()?),
        ("cid", Some(a)) => Step::Cid(a.parse().ok()?),
        ("full", None) => Step::Fullscreen,
        ("pause", None) => Step::Pause,
        ("probe", Some(a)) if !a.is_empty() => Step::Probe(a.to_owned()),
        _ => return None,
    };
    Some((at, step))
}

/// 读 `KK_PLAY_STEPS`，给每一步挂一个单次定时器。
pub(super) fn schedule_from_env() {
    let Ok(spec) = std::env::var("KK_PLAY_STEPS") else {
        return;
    };
    for (at, step) in parse(&spec) {
        slint::Timer::single_shot(Duration::from_millis(at), move || {
            println!("[player] 调试步骤 {at}ms：{step:?}");
            super::run_debug_step(step);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_action() {
        let steps = parse(
            "8000:upscale=3, 9000:quality=1,10000:cid=42,11000:full,12000:pause,13000:probe=/tmp/a:b.png",
        );
        assert_eq!(
            steps,
            vec![
                (8000, Step::Upscale(3)),
                (9000, Step::Quality(1)),
                (10000, Step::Cid(42)),
                (11000, Step::Fullscreen),
                (12000, Step::Pause),
                // 路径里的冒号不算分隔符（只按第一个拆）。
                (13000, Step::Probe("/tmp/a:b.png".to_owned())),
            ]
        );
    }

    #[test]
    fn skips_unknown_or_malformed_steps() {
        let steps = parse("x:full,1000:fly,2000:upscale,3000:upscale=a,4000:probe=,,5000:full");
        assert_eq!(steps, vec![(5000, Step::Fullscreen)]);
    }
}
