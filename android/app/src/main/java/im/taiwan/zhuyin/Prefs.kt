package im.taiwan.zhuyin

import android.content.Context

/** Keyboard-only settings (the scheme lives in settings.json, shared with the Rust core). */
object Prefs {
    private fun prefs(c: Context) = c.getSharedPreferences("keyboard", Context.MODE_PRIVATE)
    fun showTones(c: Context) = prefs(c).getBoolean("show_tones", true)
    fun setShowTones(c: Context, on: Boolean) = prefs(c).edit().putBoolean("show_tones", on).apply()
}
