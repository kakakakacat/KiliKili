import java.util.Properties

plugins { id("com.android.application") }

// 验证包与正式包的区分沿用基线（v0.1.0:android/app/build.gradle.kts，
// docs/release/SIGNING.md §6）：
// 有 key.properties 就用它签；`-Pdev` 的验证包没有密钥时退回 debug 签名，
// 正式包缺密钥直接失败。
val keyProperties = Properties().also {
    val file = rootProject.file("key.properties")
    if (file.exists()) file.inputStream().use(it::load)
}
val isDevBuild = project.hasProperty("dev")

android {
    namespace = "io.github.kakacat.kilikili"
    compileSdk = 37
    // 与 android-build.sh 同一版 NDK（#184）；libc++_shared.so 也从这一版拷。
    ndkVersion = "30.0.16248370"
    defaultConfig {
        // 正式包的应用 ID 固定不变，后续版本靠它原地升级；
        // 验证包用后缀与正式包并存，供正式发布前对照。
        applicationId = "io.github.kakacat.kilikili"
        minSdk = 24
        targetSdk = 37
        versionCode = (project.findProperty("kkVersionCode") as String?)?.toInt() ?: 1
        versionName = (project.findProperty("kkVersionName") as String?) ?: "0.2.1"
        ndk { abiFilters += "arm64-v8a" }
    }
    val release = keyProperties.getProperty("storeFile")?.let {
        signingConfigs.create("release") {
            storeFile = rootProject.file(it).takeIf { f -> f.exists() } ?: file(it)
            storePassword = keyProperties.getProperty("storePassword")
            keyAlias = keyProperties.getProperty("keyAlias")
            keyPassword = keyProperties.getProperty("keyPassword")
            enableV1Signing = true
            enableV2Signing = true
        }
    }
    buildTypes {
        release {
            signingConfig = release ?: if (isDevBuild) signingConfigs["debug"] else null
            if (isDevBuild) applicationIdSuffix = ".slint.dev"
            // Rust 的 so 由 android-build.sh 按 release 编好；Java 侧代码很少，不混淆。
            isMinifyEnabled = false
        }
        debug {
            applicationIdSuffix = ".slint.debug"
        }
    }
    // Wry 生成的 Logger.kt 要读 BuildConfig.DEBUG。
    buildFeatures { buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { jniLibs.useLegacyPackaging = true }
}

dependencies {
    // Wry 生成的 Kotlin 文件要用（与 #410 探针同一版）。
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.activity:activity-ktx:1.10.1")
    // 分享图片的 FileProvider（#448）；activity-ktx 已间接带上同一版。
    implementation("androidx.core:core:1.13.1")
}

val hasReleaseSigning = android.signingConfigs.findByName("release") != null
tasks.matching { it.name == "preReleaseBuild" }.configureEach {
    doFirst {
        check(hasReleaseSigning || isDevBuild) {
            "正式 Android 构建缺少 app-slint/android/key.properties 签名配置"
        }
    }
}
