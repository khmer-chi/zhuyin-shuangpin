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

    /** A recent clip and when it was copied (ms). */
    data class Clip(val text: String, val time: Long)

    private fun prefs(c: Context) = c.getSharedPreferences("clips", Context.MODE_PRIVATE)

    private fun load(c: Context): List<Clip> {
        val arr = JSONArray(prefs(c).getString("recent", "[]"))
        return (0 until arr.length()).map { val o = arr.getJSONObject(it); Clip(o.getString("s"), o.getLong("t")) }
    }

    /** Recent clips with their times, newest first; expired ones are dropped. */
    fun recentClips(c: Context): List<Clip> {
        val now = System.currentTimeMillis()
        val all = load(c)
        val out = all.filter { now - it.time < KEEP_MS }
        if (out.size != all.size) saveRecent(c, out)
        return out
    }

    /** Recent clips, newest first. */
    fun recent(c: Context): List<String> = recentClips(c).map { it.text }

    fun add(c: Context, text: String) {
        if (text.isBlank() || text.length > MAX_CHARS) return
        val now = System.currentTimeMillis()
        val keep = listOf(Clip(text, now)) + load(c).filter { it.text != text && now - it.time < KEEP_MS }
        saveRecent(c, keep.take(MAX))
    }

    /** Put back clips removed a moment ago (✕ or 全部清除 then 復原). */
    fun restore(c: Context, clips: List<Clip>) {
        val now = System.currentTimeMillis()
        val have = load(c)
        val merged = (have + clips.filter { cl -> have.none { it.text == cl.text } })
            .filter { now - it.time < KEEP_MS }.sortedByDescending { it.time }
        saveRecent(c, merged.take(MAX))
    }

    /** The removed clip, for 復原. */
    fun remove(c: Context, text: String): Clip? {
        val all = load(c)
        saveRecent(c, all.filter { it.text != text })
        return all.firstOrNull { it.text == text }
    }

    fun clearRecent(c: Context) = prefs(c).edit().remove("recent").apply()

    private fun saveRecent(c: Context, items: List<Clip>) {
        val arr = JSONArray()
        items.forEach { arr.put(JSONObject().put("s", it.text).put("t", it.time)) }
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

    /** Replace phrase [index] (or add it when the index is past the end); false if empty or a duplicate. */
    fun setPhrase(c: Context, index: Int, text: String): Boolean {
        val list = phrases(c).toMutableList()
        if (text.isBlank() || list.withIndex().any { it.value == text && it.index != index }) return false
        if (index in list.indices) list[index] = text else list += text
        savePhrases(c, list)
        return true
    }

    /** Put a removed phrase back where it was. */
    fun insertPhrase(c: Context, index: Int, text: String) {
        val list = phrases(c).toMutableList()
        if (text in list) return
        list.add(index.coerceIn(0, list.size), text)
        savePhrases(c, list)
    }

    fun removePhrase(c: Context, text: String) = savePhrases(c, phrases(c) - text)

    private fun savePhrases(c: Context, list: List<String>) =
        prefs(c).edit().putString("phrases", JSONArray(list).toString()).apply()
}
