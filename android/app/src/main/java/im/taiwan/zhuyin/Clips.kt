package im.taiwan.zhuyin

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/**
 * 剪貼簿 and 常用語 for the keyboard's 📋 panel. Kept only on this device, never synced:
 * recent clips for an hour (at most [MAX]), phrases until the user removes them.
 */
object Clips {
    const val MAX = 20
    const val KEEP_MS = 60 * 60 * 1000L
    /** longer copies are not kept */
    const val MAX_CHARS = 5000

    private fun prefs(c: Context) = c.getSharedPreferences("clips", Context.MODE_PRIVATE)

    /** Recent clips, newest first; expired ones are dropped. */
    fun recent(c: Context): List<String> {
        val now = System.currentTimeMillis()
        val arr = JSONArray(prefs(c).getString("recent", "[]"))
        val out = mutableListOf<String>()
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            if (now - o.getLong("t") < KEEP_MS) out += o.getString("s")
        }
        if (out.size != arr.length()) saveRecent(c, out.map { it to now })
        return out
    }

    fun add(c: Context, text: String) {
        if (text.isBlank() || text.length > MAX_CHARS) return
        val now = System.currentTimeMillis()
        val arr = JSONArray(prefs(c).getString("recent", "[]"))
        val keep = mutableListOf(text to now)
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            val s = o.getString("s")
            if (s != text && now - o.getLong("t") < KEEP_MS) keep += s to o.getLong("t")
        }
        saveRecent(c, keep.take(MAX))
    }

    fun remove(c: Context, text: String) {
        val arr = JSONArray(prefs(c).getString("recent", "[]"))
        val keep = mutableListOf<Pair<String, Long>>()
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            if (o.getString("s") != text) keep += o.getString("s") to o.getLong("t")
        }
        saveRecent(c, keep)
    }

    fun clearRecent(c: Context) = prefs(c).edit().remove("recent").apply()

    private fun saveRecent(c: Context, items: List<Pair<String, Long>>) {
        val arr = JSONArray()
        items.forEach { (s, t) -> arr.put(JSONObject().put("s", s).put("t", t)) }
        prefs(c).edit().putString("recent", arr.toString()).apply()
    }

    fun phrases(c: Context): List<String> {
        val arr = JSONArray(prefs(c).getString("phrases", "[]"))
        return (0 until arr.length()).map { arr.getString(it) }
    }

    /** false when it was already there */
    fun addPhrase(c: Context, text: String): Boolean {
        val list = phrases(c)
        if (text.isBlank() || text in list) return false
        savePhrases(c, list + text)
        return true
    }

    fun removePhrase(c: Context, text: String) = savePhrases(c, phrases(c) - text)

    private fun savePhrases(c: Context, list: List<String>) =
        prefs(c).edit().putString("phrases", JSONArray(list).toString()).apply()
}
