package io.github.kakacat.kilikili

import android.app.NativeActivity
import android.content.Intent

// Slint 的 android-activity 后端接管这个 Activity 的 Surface 与输入（#448）。
// 这里只放 Rust 经 JNI 调过来的平台动作。
class MainActivity : NativeActivity() {
    // 极验（#410）：Rust 在 Slint 线程调，Activity 切换必须回到 Java UI 线程。
    fun openWebView() {
        runOnUiThread { startActivity(Intent(this, WryActivity::class.java)) }
    }
}
