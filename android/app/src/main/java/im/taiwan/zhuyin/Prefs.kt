package im.taiwan.zhuyin

import android.content.Context

/** Keyboard-only settings (the scheme lives in settings.json, shared with the Rust core). */
object Prefs {
    private fun prefs(c: Context) = c.getSharedPreferences("keyboard", Context.MODE_PRIVATE)
    fun showTones(c: Context) = prefs(c).getBoolean("show_tones", true)
    fun setShowTones(c: Context, on: Boolean) = prefs(c).edit().putBoolean("show_tones", on).apply()
    /** keep what is copied for the 📋 panel (only on this device, for an hour) */
    fun keepClips(c: Context) = prefs(c).getBoolean("keep_clips", true)
    fun setKeepClips(c: Context, on: Boolean) = prefs(c).edit().putBoolean("keep_clips", on).apply()
}
