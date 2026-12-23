//! 点播播放器的实时超分档位与生效条件（#633），供任何宿主共用。
//!
//! 宿主只负责：把用户选的档位存起来，把 [`plan`] 的结果翻译成播放后端的
//! 选项（mpv 是 `scale` / `cscale` 与 `glsl-shaders`），以及把着色器文件
//! 随应用分发、解析成本机路径。档位里有哪些处理、什么尺寸下才处理，在这里定。
//!
//! 着色器来自 Anime4K v4.0.1（MIT，bloc97），文件名与上游发布包一致。
//! 实测依据见 `docs/m0/spikes/2026-11-24-interp-219.md` §6.3：低端机
//! （Adreno 610）连 [`UpscaleLevel::Standard`] 都跟不上 30 fps，所以档位
//! 一律由用户自己选，不按机型强制（2026-11-26 仓库所有者决定）。

/// 用户可选的超分档位。默认 [`UpscaleLevel::Off`]。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpscaleLevel {
    /// 后端默认缩放，不做额外处理。
    #[default]
    Off,
    /// 只换成高质量缩放算法（mpv `ewa_lanczossharp`），不跑着色器。
    Light,
    /// Anime4K Restore + Upscale 的 S 档：#219 里 iPhone 16 Pro Max 上
    /// 与 60 fps 插帧同时开也稳定的那一组。
    Standard,
    /// Anime4K 官方的 Mode A（Fast）组合：修复用 M 档、两级放大。
    Enhanced,
}

impl UpscaleLevel {
    /// 菜单里的顺序。
    pub const ALL: [Self; 4] = [Self::Off, Self::Light, Self::Standard, Self::Enhanced];

    /// 持久化用的键；改了就读不回旧值，别改。
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Standard => "standard",
            Self::Enhanced => "enhanced",
        }
    }

    /// 认不出的键（包括以后删掉的档位）当作关闭。
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|l| l.key() == key)
            .unwrap_or_default()
    }

    /// 这一档的着色器链，按执行顺序。
    #[must_use]
    pub const fn shaders(self) -> &'static [&'static str] {
        match self {
            Self::Off | Self::Light => &[],
            Self::Standard => &STANDARD_SHADERS,
            Self::Enhanced => &ENHANCED_SHADERS,
        }
    }
}

const STANDARD_SHADERS: [&str; 2] = [
    "Anime4K_Restore_CNN_S.glsl",
    "Anime4K_Upscale_CNN_x2_S.glsl",
];

/// Anime4K 发布包 `GLSL_Instructions_Advanced.md` 的 Mode A（Fast）。
const ENHANCED_SHADERS: [&str; 6] = [
    "Anime4K_Clamp_Highlights.glsl",
    "Anime4K_Restore_CNN_M.glsl",
    "Anime4K_Upscale_CNN_x2_M.glsl",
    "Anime4K_AutoDownscalePre_x2.glsl",
    "Anime4K_AutoDownscalePre_x4.glsl",
    "Anime4K_Upscale_CNN_x2_S.glsl",
];

/// 所有档位用到的着色器文件，去重。宿主据此打包、检查文件是否齐全。
#[must_use]
pub fn all_shader_files() -> Vec<&'static str> {
    let mut files: Vec<&str> = Vec::new();
    for level in UpscaleLevel::ALL {
        for f in level.shaders() {
            if !files.contains(f) {
                files.push(f);
            }
        }
    }
    files
}

/// 放大倍数达到这个值才跑着色器。与 Anime4K 放大着色器自带的
/// `//!WHEN OUTPUT.w MAIN.w / 1.200 >` 一致：低于它上游的放大级本来就不执行，
/// 而 Restore 级没有这道条件，会白白吃 GPU。
pub const SHADER_MIN_FACTOR: f64 = 1.2;

/// 当前这一帧该怎么处理。[`UpscalePlan::NONE`] 表示与关闭时相同。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpscalePlan {
    /// 换成高质量缩放算法。
    pub hq_scaler: bool,
    /// 要加载的着色器（文件名，按执行顺序）；空表示不加载。
    pub shaders: &'static [&'static str],
    /// 片源像素与播放区像素一一对应，亮度不用缩放：可以让 mpv 一遍画完
    /// （`gpu-dumb-mode=yes`）。只在 [`single_pass_gpu`] 说合适的 GPU 上用。
    ///
    /// mpv 默认要合并色度、把色度横竖各放大一遍、转 RGB 写 16 位中间图、再加
    /// 抖动输出，共五遍。1:1 时一遍画完的唯一画面差别是色度从 lanczos 放大变成
    /// 双线性放大；要缩放时差别就大了（缩小会有锯齿），所以不用。
    pub single_pass: bool,
}

impl UpscalePlan {
    pub const NONE: Self = Self {
        hq_scaler: false,
        shaders: &[],
        single_pass: false,
    };
}

/// `GL_RENDERER` 为 `renderer` 的 GPU 上，1:1 播放值不值得为省 GPU 换掉色度放大
/// 算法。只认量过的 Mali（#1049：Mali-G57 上 1080p 每张视频帧从约 14 ms 降下来，
/// 弹幕才跟得上 60 Hz）。电脑的显卡画五遍也不吃力，保留原来的画质。
#[must_use]
pub fn single_pass_gpu(renderer: &str) -> bool {
    renderer.starts_with("Mali")
}

/// 视频按比例放进播放区时的放大倍数（取宽、高两个方向里较小的那个）。
/// 任何一边为 0（还没拿到尺寸）时为 `None`。
#[must_use]
pub fn fit_factor(video: (u32, u32), surface: (u32, u32)) -> Option<f64> {
    let (vw, vh) = video;
    let (sw, sh) = surface;
    if vw == 0 || vh == 0 || sw == 0 || sh == 0 {
        return None;
    }
    Some((f64::from(sw) / f64::from(vw)).min(f64::from(sh) / f64::from(vh)))
}

/// 档位 + 视频显示尺寸 + 播放区物理像素尺寸 → 要做的处理。
///
/// - 不放大（倍数 ≤ 1，含缩小）或尺寸未知：什么都不做，与关闭相同。
/// - 放大但不到 [`SHADER_MIN_FACTOR`]：轻度及以上只换缩放算法。
/// - 达到 [`SHADER_MIN_FACTOR`]：标准 / 增强再加上各自的着色器。
///
/// `video` 用后端报告的**显示**尺寸（mpv 的 `dwidth` / `dheight`，已含画面
/// 比例与旋转），不是码流宽高。
#[must_use]
pub fn plan(level: UpscaleLevel, video: (u32, u32), surface: (u32, u32)) -> UpscalePlan {
    let Some(factor) = fit_factor(video, surface) else {
        return UpscalePlan::NONE;
    };
    if level == UpscaleLevel::Off || factor <= 1.0 {
        return UpscalePlan {
            // 整数相等时两个比值里总有一个恰好是 1，不会有舍入误差。
            single_pass: factor.total_cmp(&1.0).is_eq(),
            ..UpscalePlan::NONE
        };
    }
    UpscalePlan {
        hq_scaler: true,
        shaders: if factor >= SHADER_MIN_FACTOR {
            level.shaders()
        } else {
            &[]
        },
        single_pass: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_round_trips_and_unknown_is_off() {
        for level in UpscaleLevel::ALL {
            assert_eq!(UpscaleLevel::from_key(level.key()), level);
        }
        assert_eq!(UpscaleLevel::from_key("ultra"), UpscaleLevel::Off);
        assert_eq!(UpscaleLevel::from_key(""), UpscaleLevel::Off);
    }

    #[test]
    fn off_never_does_anything() {
        assert_eq!(
            plan(UpscaleLevel::Off, (640, 360), (3840, 2160)),
            UpscalePlan::NONE
        );
    }

    #[test]
    fn unknown_size_does_nothing() {
        assert_eq!(
            plan(UpscaleLevel::Enhanced, (0, 0), (1920, 1080)),
            UpscalePlan::NONE
        );
        assert_eq!(
            plan(UpscaleLevel::Enhanced, (1280, 720), (0, 0)),
            UpscalePlan::NONE
        );
    }

    #[test]
    fn no_upscale_needed_does_nothing() {
        // 1080p 放进 1080p 播放区：1 倍。
        assert_eq!(
            plan(UpscaleLevel::Enhanced, (1920, 1080), (1920, 1080)),
            UpscalePlan {
                single_pass: true,
                ..UpscalePlan::NONE
            }
        );
        // 4K 放进小窗：缩小。
        assert_eq!(
            plan(UpscaleLevel::Standard, (3840, 2160), (960, 540)),
            UpscalePlan::NONE
        );
    }

    #[test]
    fn single_pass_only_when_pixels_map_one_to_one() {
        // 平板横屏：播放区比视频高一点，上下留黑边，仍是 1:1。关闭档也算。
        let single = |video, surface| plan(UpscaleLevel::Off, video, surface).single_pass;
        assert!(single((1920, 1080), (1920, 1107)));
        assert!(single((1080, 1920), (1200, 1920)));
        // 缩小、放大、尺寸未知都不算。
        assert!(!single((1920, 1080), (1200, 675)));
        assert!(!single((1280, 720), (1920, 1107)));
        assert!(!single((0, 0), (1920, 1107)));
    }

    #[test]
    fn single_pass_is_for_mali_only() {
        assert!(single_pass_gpu("Mali-G57 MC2 (Panfrost)"));
        assert!(!single_pass_gpu("Mesa Intel(R) UHD Graphics 620 (KBL GT2)"));
        assert!(!single_pass_gpu(""));
    }

    #[test]
    fn small_upscale_only_swaps_scaler() {
        // 1080p 放进 2112×1188：1.1 倍，不到着色器门槛。
        let p = plan(UpscaleLevel::Enhanced, (1920, 1080), (2112, 1188));
        assert!(p.hq_scaler);
        assert!(p.shaders.is_empty());
    }

    #[test]
    fn large_upscale_runs_level_shaders() {
        let p = plan(UpscaleLevel::Standard, (1280, 720), (2560, 1440));
        assert!(p.hq_scaler);
        assert_eq!(p.shaders, &STANDARD_SHADERS);
        let p = plan(UpscaleLevel::Enhanced, (1280, 720), (2560, 1440));
        assert_eq!(p.shaders, &ENHANCED_SHADERS);
        // 轻度从不跑着色器。
        let p = plan(UpscaleLevel::Light, (640, 360), (3840, 2160));
        assert!(p.hq_scaler);
        assert!(p.shaders.is_empty());
    }

    #[test]
    fn factor_uses_the_tighter_side() {
        // 竖屏视频放进横屏播放区：受高度限制。
        assert_eq!(fit_factor((1080, 1920), (2560, 1440)), Some(0.75));
        // 宽银幕放进 16:9：受宽度限制。
        let f = fit_factor((1920, 800), (3840, 2160)).unwrap_or_default();
        assert!((f - 2.0).abs() < 1e-9);
    }

    #[test]
    fn threshold_is_inclusive() {
        let p = plan(UpscaleLevel::Standard, (1000, 1000), (1200, 1200));
        assert_eq!(p.shaders, &STANDARD_SHADERS);
    }

    #[test]
    fn shader_file_list_is_deduplicated() {
        let files = all_shader_files();
        assert_eq!(files.len(), 7);
        assert!(files.contains(&"Anime4K_Upscale_CNN_x2_S.glsl"));
    }
}
