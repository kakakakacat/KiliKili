package dev.kilikili.wryprobe

import android.app.NativeActivity
import android.content.Intent

class SlintActivity : NativeActivity() {
    // Slint 的回调在原生线程，Activity 切换必须回到 Java UI 线程。
    fun openWebView() {
        runOnUiThread { startActivity(Intent(this, WryActivity::class.java)) }
    }
}
