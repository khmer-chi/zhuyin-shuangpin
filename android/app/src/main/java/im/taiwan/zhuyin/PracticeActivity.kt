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

/**
 * 練習打字: type common characters and words key by key in the active scheme, on the
 * keyboard drawn here (works before the keyboard is enabled). Wrong keys are counted
 * per key; 「弱點」 drills the characters that use them.
 */
class PracticeActivity : Activity() {
    private enum class Mode(val label: String) { CHARS("單字"), WORDS("詞語"), WEAK("弱點") }

    private lateinit var p: Palette
    private lateinit var keyboard: KeyboardView
    private lateinit var target: LinearLayout
    private lateinit var hint: TextView
    private lateinit var stats: TextView
    private lateinit var notice: TextView
    private val modeViews = mutableMapOf<Mode, TextView>()

    private var chars: List<Pair<String, String>> = emptyList()
    private var words: List<Pair<String, String>> = emptyList()
    private var mode = Mode.CHARS
    private var scheme = ""

    /** current word: (han, zhuyin, keys) per character */
    private var item: List<Triple<String, String, String>> = emptyList()
    private var itemText = ""
    private var pos = 0
    private var typed = 0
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
        val modes = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            setPadding(0, (16 * dp).toInt(), 0, (8 * dp).toInt())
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

        notice = TextView(this).apply {
            setTextColor(p.muted)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            gravity = Gravity.CENTER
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
            setPadding(0, (10 * dp).toInt(), 0, (10 * dp).toInt())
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
        title = "練習打字 · " + (Native.schemes().lines().firstOrNull { it.startsWith("$scheme\t") }?.substringAfter('\t') ?: scheme)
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
    }

    // ---- items ----

    private fun misses(): JSONObject = JSONObject(prefs.getString("miss-$scheme", "{}") ?: "{}")

    private fun next() {
        notice.text = ""
        val pool: List<Pair<Pair<String, String>, Int>> = when (mode) {
            Mode.CHARS -> chars.take(500).map { it to 1 }
            Mode.WORDS -> words.map { it to 1 }
            Mode.WEAK -> {
                val m = misses()
                if (m.length() == 0) {
                    notice.text = "還沒有打錯紀錄，先練單字；打錯的鍵會記在這裡。"
                    chars.take(300).map { it to 1 }
                } else {
                    // characters whose keys were missed most; computed with the scheme via drillStart
                    chars.take(1500).mapNotNull { e ->
                        val d = Native.drillStart(e.first, e.second) ?: return@mapNotNull null
                        val w = d.lines().sumOf { l -> l.substringAfterLast('\t').sumOf { k -> m.optInt(k.toString(), 0) } }
                        if (w > 0) e to w else null
                    }.sortedByDescending { it.second }.take(80).ifEmpty { chars.take(300).map { it to 1 } }
                }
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
            pos = 0; typed = 0; missed = false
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
        if (lastPress > 0) activeMs += minOf(now - lastPress, 3000)
        lastPress = now
        val r = Native.drillPress(c.code)
        if (r == 0) return
        keys++
        if (r < 0) {
            missed = true
            val want = (-r).toChar().toString()
            val m = misses()
            m.put(want, m.optInt(want, 0) + 1)
            prefs.edit().putString("miss-$scheme", m.toString()).apply()
            keyboard.wrongKey = c.toString()
            keyboard.hintKey = want
            ui.removeCallbacksAndMessages(null)
            ui.postDelayed({ keyboard.wrongKey = null }, 500)
            target.animate().translationX(12f).setDuration(50).withEndAction {
                target.animate().translationX(-12f).setDuration(50).withEndAction { target.animate().translationX(0f).setDuration(50) }
            }
            render()
            return
        }
        good++
        keyboard.hintKey = null
        keyboard.wrongKey = null
        when (r) {
            1 -> typed++
            2 -> { pos++; typed = 0; done++ }
            3 -> {
                pos++; typed = 0; done++
                streak = if (missed) 0 else streak + 1
                if (streak > prefs.getInt("best", 0)) prefs.edit().putInt("best", streak).apply()
                render()
                ui.postDelayed({ next() }, 260)
                return
            }
        }
        render()
    }

    // ---- drawing ----

    private fun renderModes() {
        val dp = resources.displayMetrics.density
        for ((m, v) in modeViews) {
            val on = m == mode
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
        val minutes = activeMs / 60000.0
        val speed = if (minutes > 0.05) "%.0f 字/分".format(done / minutes) else "— 字/分"
        val acc = if (keys > 0) "%.0f%%".format(good * 100.0 / keys) else "—"
        stats.text = "速度 $speed · 正確率 $acc · 連對 $streak（最佳 ${prefs.getInt("best", 0)}）"
    }
}
