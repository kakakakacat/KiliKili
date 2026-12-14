//! 软键盘挡住窗口多高：把系统报上来的一串值滤成「界面该让到哪」（#868）。
//!
//! Android 11 起键盘弹出 / 收起是带动画的，系统先把**动画终点**的占高整个报
//! 一次（`onApplyWindowInsets`），紧接着再从**起点**开始逐帧报中间值
//! （`WindowInsetsAnimation.onProgress`）。Slint 的 Android 后端两路都原样转给
//! 窗口，界面若直接跟着走，键盘还没出来面板就先跳到终点（键盘高时直接顶到
//! 屏幕最上面），下一帧又落回底边，再随键盘升上去——就是「先冲顶再落下」。
//! iOS（winit）与 Android 10 及以下只报终点，没有中间值。
//!
//! 这里的规则：一个与当前目标不同的新值就是新的终点；随后落在「上一个目标 →
//! 新终点」之间的值都当作这次动画的中间帧，忽略，直到收到终点本身或超过
//! [`SETTLE_MS`]。宿主拿到目标后自己用一条动画把面板挪过去，于是只平滑地
//! 移动一次。规则与宿主无关，换宿主也得这样滤，所以放在这里（AGENTS.md §2）。

/// 两个占高差不到这么多（逻辑像素）就算同一个值。
pub const SAME_EPS: f32 = 0.5;

/// 一次键盘动画最多等这么久（毫秒）：Android 键盘动画约 250–300 ms；过了还
/// 没收到终点（比如弹到一半被用户收回），就认最后收到的那个值。
pub const SETTLE_MS: u64 = 500;

/// 软键盘占高过滤器。占高从窗口底边往上算，单位是逻辑像素；没有键盘是 0。
#[derive(Debug, Clone, Default)]
pub struct KeyboardInsetFilter {
    /// 交给界面的目标占高。
    target: f32,
    /// 这次动画的起点（换成 `target` 之前的目标）。
    from: f32,
    /// 这次动画从什么时候开始等终点（毫秒，宿主自定的单调时钟）；`None` 是没在等。
    waiting_since: Option<u64>,
    /// 最后收到的原始值。
    latest: f32,
}

impl KeyboardInsetFilter {
    /// 没有键盘的初始状态。
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前交给界面的目标占高。
    pub fn target(&self) -> f32 {
        self.target
    }

    /// 收到系统报的一个占高（`now_ms` 是单调时钟），返回界面该让的目标占高。
    pub fn observe(&mut self, height: f32, now_ms: u64) -> f32 {
        let h = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        self.latest = h;
        if same(h, self.target) {
            // 终点到了（或没变）：这次动画结束。
            self.waiting_since = None;
            return self.target;
        }
        if let Some(since) = self.waiting_since {
            let (lo, hi) = if self.from <= self.target {
                (self.from, self.target)
            } else {
                (self.target, self.from)
            };
            let in_range = h >= lo - SAME_EPS && h <= hi + SAME_EPS;
            if in_range && now_ms.saturating_sub(since) < SETTLE_MS {
                // 动画中间帧。
                return self.target;
            }
        }
        // 新的终点。
        self.from = self.target;
        self.target = h;
        self.waiting_since = Some(now_ms);
        self.target
    }

    /// 宿主在 [`Self::deadline`] 到点时调：还没等到终点就认最后收到的值。
    pub fn settle(&mut self, now_ms: u64) -> f32 {
        if let Some(since) = self.waiting_since
            && now_ms.saturating_sub(since) >= SETTLE_MS
        {
            self.waiting_since = None;
            self.target = self.latest;
        }
        self.target
    }

    /// 正在等终点时，最晚什么时候该调 [`Self::settle`]；不在等时是 `None`。
    pub fn deadline(&self) -> Option<u64> {
        self.waiting_since
            .map(|since| since.saturating_add(SETTLE_MS))
    }
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < SAME_EPS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 依次喂入 `(占高, 时刻)`，返回每一步的目标。
    fn run(f: &mut KeyboardInsetFilter, seq: &[(f32, u64)]) -> Vec<f32> {
        seq.iter().map(|&(h, t)| f.observe(h, t)).collect()
    }

    #[test]
    fn android_show_jumps_once_to_end_state() {
        // 先报终点 300，再从 0 逐帧升到 300。
        let mut f = KeyboardInsetFilter::new();
        let out = run(
            &mut f,
            &[
                (300.0, 0),
                (0.0, 1),
                (40.0, 17),
                (150.0, 100),
                (280.0, 230),
                (300.0, 260),
            ],
        );
        assert!(out.iter().all(|&t| t == 300.0), "{out:?}");
        assert_eq!(f.deadline(), None);
    }

    #[test]
    fn android_hide_drops_once_to_zero() {
        let mut f = KeyboardInsetFilter::new();
        f.observe(300.0, 0);
        f.observe(300.0, 10);
        let out = run(
            &mut f,
            &[
                (0.0, 1000),
                (300.0, 1001),
                (200.0, 1100),
                (20.0, 1230),
                (0.0, 1260),
            ],
        );
        assert!(out.iter().all(|&t| t == 0.0), "{out:?}");
        assert_eq!(f.deadline(), None);
    }

    #[test]
    fn end_state_only_streams_pass_through() {
        // iOS / Android 10 及以下：只报终点。
        let mut f = KeyboardInsetFilter::new();
        assert_eq!(f.observe(336.0, 0), 336.0);
        assert_eq!(f.observe(336.0, 5), 336.0);
        assert_eq!(f.deadline(), None);
        assert_eq!(f.observe(0.0, 2000), 0.0);
        assert_eq!(f.observe(0.0, 2005), 0.0);
        assert_eq!(f.deadline(), None);
    }

    #[test]
    fn progress_only_streams_still_follow() {
        // 没有先报终点、只有逐帧值时，每一帧都在上一段之外，照样跟上。
        let mut f = KeyboardInsetFilter::new();
        let out = run(&mut f, &[(10.0, 0), (60.0, 16), (180.0, 100), (300.0, 250)]);
        assert_eq!(out, vec![10.0, 60.0, 180.0, 300.0]);
    }

    #[test]
    fn height_change_outside_the_animation_is_a_new_target() {
        // 键盘已弹出后候选栏出现，变高 40。
        let mut f = KeyboardInsetFilter::new();
        f.observe(300.0, 0);
        f.observe(300.0, 260);
        assert_eq!(f.observe(340.0, 2000), 340.0);
        // 再变回去：新终点 300。
        assert_eq!(f.observe(300.0, 3000), 300.0);
    }

    #[test]
    fn cancelled_animation_settles_on_last_value_after_timeout() {
        // 弹到一半被收回：终点 300 之后系统报回 0，再也不到 300。
        let mut f = KeyboardInsetFilter::new();
        f.observe(300.0, 0);
        assert_eq!(f.observe(0.0, 1), 300.0);
        assert_eq!(f.observe(80.0, 60), 300.0);
        assert_eq!(f.observe(0.0, 200), 300.0);
        assert_eq!(f.deadline(), Some(SETTLE_MS));
        // 没到点时不动。
        assert_eq!(f.settle(SETTLE_MS - 1), 300.0);
        assert_eq!(f.settle(SETTLE_MS), 0.0);
        assert_eq!(f.deadline(), None);
    }

    #[test]
    fn late_in_range_value_counts_as_new_target() {
        let mut f = KeyboardInsetFilter::new();
        f.observe(300.0, 0);
        // 超过等待时长后再来的区间内的值就是新终点。
        assert_eq!(f.observe(120.0, SETTLE_MS + 10), 120.0);
    }

    #[test]
    fn bad_input_is_treated_as_no_keyboard() {
        let mut f = KeyboardInsetFilter::new();
        assert_eq!(f.observe(-5.0, 0), 0.0);
        assert_eq!(f.observe(f32::NAN, 1), 0.0);
        assert_eq!(f.deadline(), None);
    }
}
