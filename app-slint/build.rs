fn main() {
    // iOS 把简体中文字体编进二进制（#206，`src/fonts_ios.rs`）；字体不进仓库，
    // 缺了就在这里说清楚怎么补，别让 include_bytes! 报一句找不到文件。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/NotoSansSC-VF.ttf");
        println!("cargo:rerun-if-changed={}", font.display());
        if !font.exists() {
            panic!("iOS 构建缺中文字体：先运行 tool/fetch-cjk-font.sh（#206）");
        }
    }
    // macOS 安装包（#450）把 libmpv 及其依赖的 FFmpeg 等框架放进
    // KiliKili.app/Contents/Frameworks，框架之间用 `@rpath/…` 互相引用。
    // 运行期 dlopen 的那份 Mpv 解析这些依赖时会用到主程序的 rpath，所以给
    // 可执行文件加上这一条；开发时这个目录不存在，dyld 直接跳过。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path/../Frameworks");
        let mut render = cc::Build::new();
        render
            .file("apple/render.m")
            .flag("-fobjc-arc")
            .flag("-Wno-deprecated-declarations");
        render.compile("kk_apple_render");
        // @available 会调用 Clang 的版本检查；rustc 的 -nodefaultlibs 不会
        // 带上 compiler-rt。跟随编译 render.m 的工具链，避免写死 Xcode 路径。
        let resource_dir = render
            .get_compiler()
            .to_command()
            .arg("-print-resource-dir")
            .output()
            .unwrap_or_else(|err| panic!("无法查询 macOS Clang 运行库目录：{err}"));
        assert!(
            resource_dir.status.success(),
            "查询 macOS Clang 运行库目录失败：{}",
            String::from_utf8_lossy(&resource_dir.stderr)
        );
        let resource_dir = std::str::from_utf8(&resource_dir.stdout)
            .unwrap_or_else(|err| panic!("Clang 运行库目录不是有效 UTF-8：{err}"));
        let runtime = std::path::Path::new(resource_dir.trim()).join("lib/darwin");
        assert!(
            runtime.join("libclang_rt.osx.a").is_file(),
            "macOS 工具链缺少 {}",
            runtime.join("libclang_rt.osx.a").display()
        );
        println!("cargo:rustc-link-search=native={}", runtime.display());
        // 最终链接时选择目标架构，不把 Xcode 的通用归档嵌入 Rust rlib。
        println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
        println!("cargo:rerun-if-changed=apple/render.m");
        for framework in [
            "AppKit",
            "AVFoundation",
            "CoreMedia",
            "CoreVideo",
            "IOSurface",
            "Metal",
            "OpenGL",
            "QuartzCore",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    // Windows 的 exe 默认主线程栈只有 1 MiB（Linux / macOS 是 8 MiB）。正式包走
    // `release` profile（LTO + 单 codegen unit），.slint 生成的组件构造内联后
    // 启动时就把栈压穿，0.2.0 双击即崩、无任何提示（#814，0xc00000fd）。
    // `fast-release` 验证包同样会崩（#817 的验证包实测），只是发版前没人在
    // Windows 上启动过，所以没被发现。
    // 设成 8 MiB 与另外两个桌面对齐，给之后懒创建的页面留余量；iOS 同一问题
    // 已在 `ios/project.yml` 里用 `-stack_size` 设了同样大小（#637）。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        const MAIN_STACK: u32 = 8 * 1024 * 1024;
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/STACK:{MAIN_STACK}");
        } else {
            println!("cargo:rustc-link-arg-bins=-Wl,--stack,{MAIN_STACK}");
        }
    }
    build_info();
    // 失败时让构建直接停下：`slint-build` 的报错带行列号，比运行时找不到
    // 组件好查得多。
    if let Err(e) = slint_build::compile("ui/app.slint") {
        panic!("Slint 编译失败: {e}");
    }
}

/// 关于页与检查更新要的构建信息（#611，基线 `BuildConfig` 的 `pili.time` /
/// `pili.hash`，由打包脚本传入）。
///
/// 发布构建（#450）在环境变量里给 `KK_BUILD_TIME`（Unix 秒）与 `KK_COMMIT_HASH`；
/// 没给时取 `SOURCE_DATE_EPOCH` / 当前时间与 `git rev-parse HEAD`。本机开发构建
/// 里这两个值只在构建脚本重跑时更新（改了 `ui/` 或这两个环境变量），会旧一些；
/// 调试构建本来就不检查更新（同基线 `kDebugMode`），旧了只影响显示。
fn build_info() {
    println!("cargo:rerun-if-env-changed=KK_BUILD_TIME");
    println!("cargo:rerun-if-env-changed=KK_COMMIT_HASH");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let time = env("KK_BUILD_TIME")
        .or_else(|| env("SOURCE_DATE_EPOCH"))
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
        });
    let hash = env("KK_COMMIT_HASH")
        .or_else(|| {
            std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "N/A".to_owned());
    println!("cargo:rustc-env=KK_BUILD_TIME={time}");
    println!("cargo:rustc-env=KK_COMMIT_HASH={hash}");
}
