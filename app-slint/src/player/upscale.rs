//! 实时超分（#633）的宿主部分：着色器文件的分发与档位的显示名。
//!
//! 哪一档跑哪些着色器、什么尺寸下才跑，在 `bili_domain::player_upscale`。
//! 这里只做平台的事：mpv 的 `glsl-shaders` 收的是文件路径，所以把编进程序的
//! 着色器写到本地存储旁边的目录里再交出去；iOS（#637）直接读取签名 app
//! bundle 的 `anime4k/` 资源，不向可写目录释放文件。

use std::path::{Path, PathBuf};

use bili_domain::player_upscale::UpscaleLevel;

/// Anime4K v4.0.1（MIT，bloc97），许可证在 `shaders/anime4k/LICENSE`，
/// 每个文件头里也带着。文件名必须与 `player_upscale` 里的一致（有测试核）。
#[cfg(any(not(target_os = "ios"), test))]
const SHADERS: &[(&str, &str)] = &[
    (
        "Anime4K_AutoDownscalePre_x2.glsl",
        include_str!("../../shaders/anime4k/Anime4K_AutoDownscalePre_x2.glsl"),
    ),
    (
        "Anime4K_AutoDownscalePre_x4.glsl",
        include_str!("../../shaders/anime4k/Anime4K_AutoDownscalePre_x4.glsl"),
    ),
    (
        "Anime4K_Clamp_Highlights.glsl",
        include_str!("../../shaders/anime4k/Anime4K_Clamp_Highlights.glsl"),
    ),
    (
        "Anime4K_Restore_CNN_M.glsl",
        include_str!("../../shaders/anime4k/Anime4K_Restore_CNN_M.glsl"),
    ),
    (
        "Anime4K_Restore_CNN_S.glsl",
        include_str!("../../shaders/anime4k/Anime4K_Restore_CNN_S.glsl"),
    ),
    (
        "Anime4K_Upscale_CNN_x2_M.glsl",
        include_str!("../../shaders/anime4k/Anime4K_Upscale_CNN_x2_M.glsl"),
    ),
    (
        "Anime4K_Upscale_CNN_x2_S.glsl",
        include_str!("../../shaders/anime4k/Anime4K_Upscale_CNN_x2_S.glsl"),
    ),
];

/// 着色器目录名（建在本地存储旁边）。换版本时改名，旧目录自然作废。
pub(super) const DIR_NAME: &str = "shaders-anime4k-v4.0.1";

/// 把着色器写进目录 `dir`（已有且内容一致的不重写），返回该目录。
/// 写不出来时返回 `None` 并打日志：超分退化成只换缩放算法。
#[cfg(not(target_os = "ios"))]
pub(super) fn ensure_shader_dir(dir: Option<PathBuf>) -> Option<PathBuf> {
    let dir = dir?;
    if let Err(e) = write_shaders(&dir) {
        eprintln!("[player] 超分着色器写不出来（{}）：{e}", dir.display());
        return None;
    }
    Some(dir)
}

#[cfg(any(not(target_os = "ios"), test))]
fn write_shaders(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in SHADERS {
        let path = dir.join(name);
        let same = std::fs::read(&path).is_ok_and(|old| old == text.as_bytes());
        if !same {
            std::fs::write(&path, text)?;
        }
    }
    Ok(())
}

/// iOS 的可执行文件就在 `.app/` 根目录；Xcode 以 folder resource 保留
/// `anime4k/`，避免 GLSL 文件被展开或改名。资源缺失按既有失败路径报日志。
#[cfg(target_os = "ios")]
pub(super) fn ensure_shader_dir(_storage_dir: Option<PathBuf>) -> Option<PathBuf> {
    let result = std::env::current_exe().and_then(|exe| {
        let bundle = exe
            .parent()
            .ok_or_else(|| std::io::Error::other("iOS 可执行文件没有 bundle 目录"))?;
        bundled_shader_dir(bundle)
    });
    match result {
        Ok(dir) => Some(dir),
        Err(e) => {
            eprintln!("[player] 超分 bundle 资源不可用：{e}");
            None
        }
    }
}

#[cfg(any(target_os = "ios", test))]
fn bundled_shader_dir(bundle: &Path) -> std::io::Result<PathBuf> {
    let dir = bundle.join("anime4k");
    for name in bili_domain::player_upscale::all_shader_files() {
        let path = dir.join(name);
        if !path.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("缺少着色器 {}", path.display()),
            ));
        }
    }
    Ok(dir)
}

/// 本地存储里的键。
pub(super) const KEY_LEVEL: &str = "player.upscale";

/// 菜单里的显示名（文案留在宿主，AGENTS.md §2）。
pub(super) fn label(level: UpscaleLevel) -> &'static str {
    match level {
        UpscaleLevel::Off => "关闭",
        UpscaleLevel::Light => "轻度",
        UpscaleLevel::Standard => "标准",
        UpscaleLevel::Enhanced => "增强",
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)] // 前提不成立时就该崩掉并指出原因
mod tests {
    use super::*;
    use bili_domain::player_upscale::all_shader_files;

    #[test]
    fn embedded_shaders_match_domain_list() {
        let mut embedded: Vec<&str> = SHADERS.iter().map(|(n, _)| *n).collect();
        let mut wanted = all_shader_files();
        embedded.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(embedded, wanted);
    }

    #[test]
    #[cfg(not(target_os = "ios"))]
    fn writes_and_reuses_shader_files() {
        let base = std::env::temp_dir().join(format!("kk-upscale-test-{}", std::process::id()));
        let dir = ensure_shader_dir(Some(base.clone())).expect("目录可写");
        for (name, text) in SHADERS {
            assert_eq!(
                std::fs::read_to_string(dir.join(name)).ok().as_deref(),
                Some(*text)
            );
        }
        // 第二次不报错（已有文件内容一致时不重写）。
        assert!(ensure_shader_dir(Some(base.clone())).is_some());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn bundle_requires_complete_shader_chain_without_writing_files() {
        let bundle = std::env::temp_dir().join(format!("kk-upscale-bundle-{}", std::process::id()));
        let dir = bundle.join("anime4k");
        assert!(bundled_shader_dir(&bundle).is_err());
        assert!(!bundle.exists());
        write_shaders(&dir).expect("模拟 bundle 可写");
        assert_eq!(bundled_shader_dir(&bundle).expect("完整资源"), dir);
        std::fs::remove_file(dir.join(UpscaleLevel::Standard.shaders()[0])).expect("移除必需资源");
        assert!(bundled_shader_dir(&bundle).is_err());
        std::fs::remove_dir_all(bundle).expect("清理模拟 bundle");
    }
}
