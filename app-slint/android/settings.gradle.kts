// Slint 宿主的 Android 外壳（#448）。只负责打包：界面与业务都在
// `libkilikili_slint.so` 里，由 `../android-build.sh` 先编好放进 jniLibs。
pluginManagement { repositories { google(); mavenCentral(); gradlePluginPortal() } }
dependencyResolutionManagement { repositories { google(); mavenCentral() } }
plugins {
    // 与 Flutter 外壳（android/settings.gradle.kts）同一版 AGP。
    id("com.android.application") version "9.1.0" apply false
}
rootProject.name = "kilikili-slint"
include(":app")
