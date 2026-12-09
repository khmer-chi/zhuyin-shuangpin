package im.taiwan.zhuyin

import android.app.Activity
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import java.time.LocalDate
import kotlin.math.ceil

/**
 * 練習打字: type common characters and words key by key in the active scheme, on the
 * keyboard drawn here (works before the keyboard is enabled).
 *
 * 關卡: the finals are unlocked six at a time, most frequent first (all initials from the
 * start); a level is passed with 18 of the last 20 characters right. Each key keeps a
 * decaying score (+1 right, −2 missed) shown as a bar on the key; 「弱點」 drills the
 * characters whose keys have the highest decaying miss score. A daily 3 minutes goal
 * with a streak; records are only against the user's own best speed.
 */
class PracticeActivity : Activity() {
    private enum class Mode(val label: String) { LEVEL("關卡"), WORDS("詞語"), WEAK("弱點") }

    private lateinit var p: Palette
    private lateinit var keyboard: KeyboardView
    private lateinit var target: LinearLayout
    private lateinit var hint: TextView
    private lateinit var stats: TextView
    private lateinit var notice: TextView
    private lateinit var levelBar: LinearLayout
    private lateinit var levelText: TextView
    private lateinit var levelPrev: TextView
    private lateinit var levelNext: TextView
    private val modeViews = mutableMapOf<Mode, TextView>()

    private var chars: List<Pair<String, String>> = emptyList()
    private var words: List<Pair<String, String>> = emptyList()
    /** finals (without initial and tone), most frequent first; "" is a syllable that is only an initial (ㄓ ㄕ …) */
    private var finals: List<String> = emptyList()
    private var mode = Mode.LEVEL
    private var scheme = ""
    private var level = 1

    /** current word: (han, zhuyin, keys) per character */
    private var item: List<Triple<String, String, String>> = emptyList()
    private var itemText = ""
    private var pos = 0
    private var typed = 0
    /** a key of the current character was missed */
    private var charMissed = false
    private var missed = false

    private var keys = 0
    private var good = 0
    private var done = 0
    private var activeMs = 0L
    private var lastPress = 0L
    private var streak = 0
    private val ui = Handler(Looper.getMainLooper())

    private val prefs by lazy { getSharedPreferences("practice", MODE_PRIVATE) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Native.ensure(this)
        p = Palette.of(this)
        val dp = resources.displayMetrics.density
        loadData()

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
        }
        col.addView(TextView(this).apply {
            text = "剛開始會比較慢，每天練 3 分鐘，約一兩週就會順手。"
            setTextColor(p.muted)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            gravity = Gravity.CENTER
            setPadding((12 * dp).toInt(), (12 * dp).toInt(), (12 * dp).toInt(), 0)
        })
        val modes = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            setPadding(0, (10 * dp).toInt(), 0, (6 * dp).toInt())
        }
        for (m in Mode.values()) {
            val v = TextView(this).apply {
                text = m.label
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                setPadding((18 * dp).toInt(), (8 * dp).toInt(), (18 * dp).toInt(), (8 * dp).toInt())
                setOnClickListener { mode = m; renderModes(); next() }
            }
            modeViews[m] = v
            modes.addView(v, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                marginStart = (4 * dp).toInt(); marginEnd = (4 * dp).toInt()
            })
        }
        col.addView(modes)

        fun arrow(label: String, desc: String, delta: Int) = TextView(this).apply {
            text = label
            contentDescription = desc
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
            setPadding((16 * dp).toInt(), 0, (16 * dp).toInt(), 0)
            setOnClickListener { setLevel(level + delta) }
        }
        levelPrev = arrow("‹", "上一關", -1)
        levelNext = arrow("›", "下一關", 1)
        levelText = TextView(this).apply {
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            gravity = Gravity.CENTER
        }
        levelBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(levelPrev, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT))
            addView(levelText, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(levelNext, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT))
        }
        col.addView(levelBar)

        notice = TextView(this).apply {
            setTextColor(p.initial)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            gravity = Gravity.CENTER
            setPadding(0, (4 * dp).toInt(), 0, 0)
        }
        col.addView(notice)

        target = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
        }
        col.addView(target, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        hint = TextView(this).apply {
            setTextColor(p.muted)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            gravity = Gravity.CENTER
            typeface = Typeface.MONOSPACE
        }
        col.addView(hint)
        stats = TextView(this).apply {
            setTextColor(p.muted)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            gravity = Gravity.CENTER
            setPadding((8 * dp).toInt(), (10 * dp).toInt(), (8 * dp).toInt(), (10 * dp).toInt())
        }
        col.addView(stats)

        keyboard = KeyboardView(this, ::onKey)
        keyboard.showTones = false
        col.addView(keyboard)

        col.setOnApplyWindowInsetsListener { v, insets ->
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            }
            insets
        }
        setContentView(col)
    }

    override fun onResume() {
        super.onResume()
        Native.reloadSettings()
        scheme = Native.currentScheme()
        keyboard.setLabels(Native.keyLabels(scheme))
        keyboard.haptics = Prefs.haptics(this)
        keyboard.sound = Prefs.sound(this)
        title = "練習打字 · " + (Native.schemes().lines().firstOrNull { it.startsWith("$scheme\t") }?.substringAfter('\t') ?: scheme)
        level = prefs.getInt("level-$scheme", 1).coerceIn(1, maxLevel())
        renderModes()
        next()
    }

    private fun loadData() {
        val json = JSONObject(assets.open("practice.json").bufferedReader().use { it.readText() })
        fun list(name: String): List<Pair<String, String>> {
            val a: JSONArray = json.getJSONArray(name)
            return (0 until a.length()).map { val e = a.getJSONArray(it); e.getString(0) to e.getString(1) }
        }
        chars = list("chars")
        words = list("words")
        // finals by how often they come up; the list is ordered by character frequency,
        // so earlier characters weigh more
        val weight = mutableMapOf<String, Double>()
        chars.forEachIndexed { rank, (_, zy) ->
            val f = finalOf(zy)
            weight[f] = (weight[f] ?: 0.0) + 1.0 / (1 + rank / 50.0)
        }
        finals = weight.entries.sortedByDescending { it.value }.map { it.key }
    }

    // ---- levels ----

    private fun levelCount() = maxOf(1, ceil(finals.size / FINALS_PER_LEVEL.toDouble()).toInt())
    private fun maxLevel() = prefs.getInt("maxLevel-$scheme", 1).coerceIn(1, levelCount())
    private fun unlocked(l: Int) = finals.take(l * FINALS_PER_LEVEL).toSet()
    private fun newFinals(l: Int) = finals.drop((l - 1) * FINALS_PER_LEVEL).take(FINALS_PER_LEVEL)
    /** the last results in this level, '1' right '0' missed */
    private fun window(l: Int) = prefs.getString("win-$scheme-$l", "") ?: ""

    private fun setLevel(l: Int) {
        val n = l.coerceIn(1, maxLevel())
        if (n == level) return
        level = n
        prefs.edit().putInt("level-$scheme", level).apply()
        next()
    }

    /** One character of a level typed: count it, and pass the level at 18 of the last 20. */
    private fun recordLevel(right: Boolean) {
        val w = (window(level) + if (right) "1" else "0").takeLast(LEVEL_QUESTIONS)
        prefs.edit().putString("win-$scheme-$level", w).apply()
        val passed = w.length >= LEVEL_QUESTIONS && w.count { it == '1' } >= LEVEL_QUESTIONS * 9 / 10
        if (passed && level == maxLevel() && level < levelCount()) {
            prefs.edit().putInt("maxLevel-$scheme", level + 1).putInt("level-$scheme", level + 1).apply()
            level++
            notice.text = "過關！第 $level 關解鎖了，新韻母：" + newFinals(level).joinToString(" ") { label(it) }
        }
    }

    private fun label(f: String) = if (f.isEmpty()) "（只有聲母）" else f

    // ---- key scores ----

    private fun json(name: String): JSONObject = JSONObject(prefs.getString("$name-$scheme", "{}") ?: "{}")

    /** +1 / −2 with older presses fading (each press of the key keeps 90% of the score). */
    private fun score(key: String, right: Boolean) {
        val prof = json("prof")
        prof.put(key, prof.optDouble(key, 0.0) * 0.9 + if (right) 1.0 else -2.0)
        val err = json("err")
        err.put(key, err.optDouble(key, 0.0) * 0.9 + if (right) 0.0 else 1.0)
        prefs.edit().putString("prof-$scheme", prof.toString()).putString("err-$scheme", err.toString()).apply()
    }

    private fun showProficiency() {
        val prof = json("prof")
        keyboard.proficiency = prof.keys().asSequence().associateWith { (prof.optDouble(it, 0.0) / 10.0).coerceIn(-1.0, 1.0).toFloat() }
    }

    // ---- daily goal ----

    private fun today() = LocalDate.now().toString()

    private fun addPracticeTime(ms: Long) {
        val day = today()
        val total = (if (prefs.getString("day", "") == day) prefs.getLong("dayMs", 0) else 0) + ms
        val e = prefs.edit().putString("day", day).putLong("dayMs", total)
        if (total >= GOAL_MS && prefs.getString("goalDay", "") != day) {
            val yesterday = LocalDate.now().minusDays(1).toString()
            val days = if (prefs.getString("goalDay", "") == yesterday) prefs.getInt("goalStreak", 0) + 1 else 1
            e.putString("goalDay", day).putInt("goalStreak", days)
            notice.text = "今天的 3 分鐘完成了！已經連續 $days 天"
        }
        e.apply()
    }

    private fun todayMs() = if (prefs.getString("day", "") == today()) prefs.getLong("dayMs", 0) else 0L

    private fun goalStreak(): Int {
        val last = prefs.getString("goalDay", "") ?: ""
        val ok = last == today() || last == LocalDate.now().minusDays(1).toString()
        return if (ok) prefs.getInt("goalStreak", 0) else 0
    }

    // ---- items ----

    private fun finalOf(zhuyin: String): String {
        val s = zhuyin.filter { it !in "ˉˊˇˋ˙ " }
        return if (s.isNotEmpty() && s[0] in INITIALS) s.substring(1) else s
    }

    private fun next() {
        if (notice.text.startsWith("還沒有")) notice.text = ""
        levelBar.visibility = if (mode == Mode.LEVEL) View.VISIBLE else View.GONE
        val pool: List<Pair<Pair<String, String>, Int>> = when (mode) {
            Mode.LEVEL -> {
                val open = unlocked(level)
                val fresh = newFinals(level).toSet()
                chars.mapNotNull { e ->
                    val f = finalOf(e.second)
                    when (f) {
                        in fresh -> e to 3 // the new finals come up more
                        in open -> e to 1
                        else -> null
                    }
                }.ifEmpty { chars.take(300).map { it to 1 } }
            }
            Mode.WORDS -> words.map { it to 1 }
            Mode.WEAK -> {
                val err = json("err")
                val weak = chars.mapNotNull { e ->
                    val d = Native.drillStart(e.first, e.second) ?: return@mapNotNull null
                    val w = d.lines().sumOf { l -> l.substringAfterLast('\t').sumOf { k -> err.optDouble(k.toString(), 0.0) } }
                    if (w > 0.3) e to (w * 10).toInt().coerceAtLeast(1) else null
                }.sortedByDescending { it.second }.take(80)
                if (weak.isEmpty()) {
                    notice.text = "還沒有常打錯的鍵，先練關卡；打錯的鍵會記在這裡，練對了會慢慢消失。"
                    chars.take(300).map { it to 1 }
                } else weak
            }
        }
        for (tries in 0 until 40) {
            val total = pool.sumOf { it.second }
            var r = (Math.random() * total).toInt()
            val e = pool.firstOrNull { r -= it.second; r < 0 }?.first ?: pool.first().first
            if (e.first == itemText && pool.size > 1) continue
            val d = Native.drillStart(e.first, e.second) ?: continue
            item = d.lines().map { val c = it.split('\t'); Triple(c[0], c[1], c[2]) }
            itemText = e.first
            pos = 0; typed = 0; missed = false; charMissed = false
            keyboard.hintKey = null
            keyboard.wrongKey = null
            render()
            return
        }
    }

    // ---- typing ----

    private fun onKey(k: KeyDef) {
        val c = when (k.kind) {
            Kind.CHAR -> k.value[0]
            Kind.SPACE -> ' '
            else -> return
        }
        if (pos >= item.size) return
        val now = SystemClock.elapsedRealtime()
        if (lastPress > 0) {
            val dt = minOf(now - lastPress, 3000)
            activeMs += dt
            addPracticeTime(dt)
        }
        lastPress = now
        val r = Native.drillPress(c.code)
        if (r == 0) return
        keys++
        if (r < 0) {
            missed = true
            charMissed = true
            val want = (-r).toChar().toString()
            score(want, false)
            keyboard.wrongKey = c.toString()
            keyboard.hintKey = want
            keyboard.reject(c)
            ui.removeCallbacksAndMessages(null)
            ui.postDelayed({ keyboard.wrongKey = null }, 500)
            target.animate().translationX(12f).setDuration(50).withEndAction {
                target.animate().translationX(-12f).setDuration(50).withEndAction { target.animate().translationX(0f).setDuration(50) }
            }
            render()
            return
        }
        good++
        score(c.toString(), true)
        keyboard.hintKey = null
        keyboard.wrongKey = null
        when (r) {
            1 -> typed++
            2 -> charDone()
            3 -> {
                charDone()
                streak = if (missed) 0 else streak + 1
                if (streak > prefs.getInt("best", 0)) prefs.edit().putInt("best", streak).apply()
                checkRecord()
                render()
                ui.postDelayed({ next() }, 260)
                return
            }
        }
        render()
    }

    private fun charDone() {
        pos++; typed = 0; done++
        if (mode == Mode.LEVEL) recordLevel(!charMissed)
        charMissed = false
    }

    /** A new personal best speed, once there is enough typed to count. */
    private fun checkRecord() {
        val minutes = activeMs / 60000.0
        if (done < 20 || minutes < 0.2) return
        val speed = (done / minutes).toInt()
        val best = prefs.getInt("bestSpeed-$scheme", 0)
        if (speed > best) {
            prefs.edit().putInt("bestSpeed-$scheme", speed).apply()
            if (best > 0) notice.text = "新紀錄！$speed 字/分（之前最快 $best）"
        }
    }

    // ---- drawing ----

    private fun renderModes() {
        val dp = resources.displayMetrics.density
        for ((m, v) in modeViews) {
            val on = m == mode
            v.isSelected = on
            v.setTextColor(if (on) p.bg else p.ink)
            v.background = GradientDrawable().apply {
                cornerRadius = 18 * dp
                setColor(if (on) p.initial else p.keyFn)
            }
        }
    }

    private fun render() {
        // the keys show the finals while a character's first key is in, like the keyboard
        keyboard.awaitingFinal = typed > 0
        showProficiency()
        target.removeAllViews()
        item.forEachIndexed { i, (han, zy, _) ->
            val color = when {
                i < pos -> p.muted
                i == pos -> p.initial
                else -> p.ink
            }
            target.addView(LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER
                setPadding(16, 0, 16, 0)
                addView(TextView(this@PracticeActivity).apply {
                    text = zy
                    setTextColor(if (i == pos) p.final else p.muted)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                    gravity = Gravity.CENTER
                })
                addView(TextView(this@PracticeActivity).apply {
                    text = han
                    setTextColor(color)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, if (item.size > 3) 44f else 60f)
                    gravity = Gravity.CENTER
                })
            })
        }
        // the keys for the current character, the typed part dimmed
        val cur = item.getOrNull(pos)
        hint.text = if (cur == null) "✓" else cur.third.uppercase().mapIndexed { i, ch ->
            val label = if (ch == ' ') "空白" else ch.toString()
            if (i < typed) "·" else label
        }.joinToString(" ")
        hint.visibility = if (cur == null) View.INVISIBLE else View.VISIBLE

        if (mode == Mode.LEVEL) {
            val w = window(level)
            val right = w.count { it == '1' }
            val acc = if (w.isEmpty()) "—" else "${right * 100 / w.length}%"
            val passed = level < maxLevel() || maxLevel() == levelCount() && w.length >= LEVEL_QUESTIONS && right >= LEVEL_QUESTIONS * 9 / 10
            levelText.text = "第 $level 關 / ${levelCount()}　新韻母：" + newFinals(level).joinToString(" ") { label(it) } +
                "\n" + (if (passed) "已過關・" else "") + "最近 ${w.length}/$LEVEL_QUESTIONS 字・正確率 $acc（90% 過關）"
            levelPrev.visibility = if (level > 1) View.VISIBLE else View.INVISIBLE
            levelNext.visibility = if (level < maxLevel()) View.VISIBLE else View.INVISIBLE
        }

        val minutes = activeMs / 60000.0
        val speed = if (minutes > 0.05) "%.0f 字/分".format(done / minutes) else "— 字/分"
        val best = prefs.getInt("bestSpeed-$scheme", 0)
        val acc = if (keys > 0) "%.0f%%".format(good * 100.0 / keys) else "—"
        val t = todayMs() / 1000
        val goal = if (t >= GOAL_MS / 1000) "今天 3 分鐘 ✓" else "今天 %d:%02d / 3:00".format(t / 60, t % 60)
        val days = goalStreak()
        stats.text = "速度 $speed" + (if (best > 0) "（最快 $best）" else "") + " · 正確率 $acc · 連對 $streak\n" +
            goal + if (days > 0) " · 連續 $days 天" else ""
    }

    companion object {
        private const val FINALS_PER_LEVEL = 6
        private const val LEVEL_QUESTIONS = 20
        private const val GOAL_MS = 3 * 60 * 1000L
        private const val INITIALS = "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙ"
    }
}
