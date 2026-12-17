package im.taiwan.zhuyin

import android.content.Context

/** Keyboard-only settings (the scheme lives in settings.json, shared with the Rust core). */
object Prefs {
    private fun prefs(c: Context) = c.getSharedPreferences("keyboard", Context.MODE_PRIVATE)
    fun showTones(c: Context) = prefs(c).getBoolean("show_tones", true)
    fun setShowTones(c: Context, on: Boolean) = prefs(c).edit().putBoolean("show_tones", on).apply()

    /** keep what is copied for the 📋 panel (only on this device, for an hour); off until
     *  the user answers the question the first 📋 asks (or ticks the box in the settings) */
    fun keepClips(c: Context) = prefs(c).getBoolean("keep_clips", false) && clipsAsked(c)
    fun setKeepClips(c: Context, on: Boolean) =
        prefs(c).edit().putBoolean("keep_clips", on).putBoolean("clips_asked", true).apply()
    /** asked, or chose in the settings (before there was a question) */
    fun clipsAsked(c: Context) = prefs(c).getBoolean("clips_asked", false) || prefs(c).contains("keep_clips")

    fun haptics(c: Context) = prefs(c).getBoolean("haptics", true)
    fun setHaptics(c: Context, on: Boolean) = prefs(c).edit().putBoolean("haptics", on).apply()
    fun sound(c: Context) = prefs(c).getBoolean("sound", false)
    fun setSound(c: Context, on: Boolean) = prefs(c).edit().putBoolean("sound", on).apply()

    /** 成對括號: 「 brings its 」, the cursor between them */
    fun pairs(c: Context) = prefs(c).getBoolean("pairs", true)
    fun setPairs(c: Context, on: Boolean) = prefs(c).edit().putBoolean("pairs", on).apply()

    /** the 雙拼 scheme to go back to from 注音（大千） with the 注/雙 key */
    fun lastShuangpin(c: Context) = prefs(c).getString("last_shuangpin", null) ?: "ziranma"
    fun setLastShuangpin(c: Context, id: String) = prefs(c).edit().putString("last_shuangpin", id).apply()

    /** the one-line "it gets faster" note was shown */
    fun introSeen(c: Context) = prefs(c).getBoolean("intro_seen", false)
    fun setIntroSeen(c: Context) = prefs(c).edit().putBoolean("intro_seen", true).apply()

    /** 注音（大千）: one key per symbol, the scheme the 注/雙 key switches to */
    const val ZHUYIN = "zhuyin"
}
