package im.taiwan.zhuyin

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Handler
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View

/** What a key does. */
enum class Kind { CHAR, TEXT, DEL, ENTER, SPACE, MODE, SYMBOLS, LETTERS, GLOBE, TONE, SHIFT }

/** English shift: off, the next letter only, or caps lock (double tap) */
enum class Shift { OFF, ONCE, LOCK }

/** One key: [value] is the letter for CHAR and the text to type for TEXT. */
data class KeyDef(val kind: Kind, val value: String = "", val label: String = value, val weight: Float = 1f)

/** Colours for light and dark, from the app icon: ivory keys, ink text, vermilion initials. */
class Palette(night: Boolean) {
    val bg = if (night) 0xFF151412.toInt() else 0xFFE6E1D6.toInt()
    val key = if (night) 0xFF2B2925.toInt() else 0xFFFFFDF8.toInt()
    val keyFn = if (night) 0xFF201F1C.toInt() else 0xFFD3CCBE.toInt()
    val keyDown = if (night) 0xFF45413A.toInt() else 0xFFF1E3C8.toInt()
    val shadow = if (night) 0xFF0B0A09.toInt() else 0xFFB9B1A2.toInt()
    val ink = if (night) 0xFFEFE9DC.toInt() else 0xFF1D1C1A.toInt()
    val muted = if (night) 0xFF8F897D.toInt() else 0xFF8A8478.toInt()
    val initial = if (night) 0xFFF07A62.toInt() else 0xFFC8402C.toInt()
    val final = if (night) 0xFF86B6EA.toInt() else 0xFF2F6AAE.toInt()
    /** practice: key to press / wrong key */
    val right = if (night) 0xFF2E5A3A.toInt() else 0xFFCDE8C8.toInt()
    val wrong = if (night) 0xFF6A2A22.toInt() else 0xFFF4C7BE.toInt()
    /** shade behind the word being fixed in the composing text */
    val focus = if (night) 0x66F07A62 else 0x40C8402C

    companion object {
        fun of(context: Context) = Palette(
            (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        )
    }
}

/** Zhuyin on a key: initials, finals, and the first symbols of syllables without an
 *  initial that start on it (自然碼 w → ㄨ); each a space-separated list. */
data class KeyLabel(val initials: String, val finals: String, val zero: String)

@SuppressLint("ViewConstructor")
class KeyboardView(context: Context, private val listener: (KeyDef) -> Unit) : View(context) {
    /** key letter → its Zhuyin */
    private var labels: Map<String, KeyLabel> = emptyMap()
    var english = false
        set(v) { field = v; relayout() }
    var symbols = false
        set(v) { field = v; relayout() }
    var shift = Shift.OFF
        set(v) { if (v != field) { field = v; invalidate() } }
    /** show the ˉ ˊ ˇ ˋ ˙ row (schemes whose tones are on 1–5) */
    var showTones = true
        set(v) { field = v; relayout() }
    /** practice: the key to press (green) and a wrong key just pressed (red) */
    var hintKey: String? = null
        set(v) { field = v; invalidate() }
    var wrongKey: String? = null
        set(v) { field = v; invalidate() }

    /** tone keys only do something while a syllable is being typed */
    var composing = false
        set(v) { if (v != field) { field = v; invalidate() } }

    /** a first key waits for its second: the keys show only the finals, otherwise only the initials */
    var awaitingFinal = false
        set(v) { if (v != field) { field = v; invalidate() } }

    private var rows: List<List<KeyDef>> = emptyList()
    private val rects = mutableListOf<Pair<RectF, KeyDef>>()
    private var pressed: KeyDef? = null
    private val repeat = Handler(Looper.getMainLooper())
    private var p = Palette.of(context)

    private val dp = resources.displayMetrics.density
    private val sp = resources.displayMetrics.scaledDensity
    private val rowHeight get() = (if (zhuyinGrid) 52 else 56) * dp
    private val toneRowHeight = 40 * dp
    private fun heightOf(row: List<KeyDef>) = if (row.firstOrNull()?.kind == Kind.TONE) toneRowHeight else rowHeight
    private val gap = 5 * dp

    private val bounds = android.graphics.Rect()
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }

    fun setLabels(lines: String) {
        labels = lines.lines().filter { it.isNotBlank() }.associate {
            val c = it.split('\t')
            c[0] to KeyLabel(c.getOrElse(1) { "" }, c.getOrElse(2) { "" }, c.getOrElse(3) { "" })
        }
        relayout()
    }

    private fun relayout() {
        p = Palette.of(context)
        rows = if (symbols) symbolRows() else letterRows()
        requestLayout()
        invalidate()
    }

    /** 注音 layout (symbols on the digits): drawn as a phone Zhuyin keyboard, 11 aligned columns */
    private val zhuyinGrid get() = !english && !symbols && labels.containsKey("1")

    private fun letterRows(): List<List<KeyDef>> {
        val used = labels.keys
        fun chars(s: String) = s.map { KeyDef(Kind.CHAR, it.toString()) }
        if (zhuyinGrid) {
            return listOf(
                chars("1234567890-"),
                chars("qwertyuiop") + KeyDef(Kind.TEXT, "，"),
                chars("asdfghjkl;") + KeyDef(Kind.TEXT, "。"),
                chars("zxcvbnm,./") + KeyDef(Kind.DEL, label = "⌫"),
                listOf(
                    KeyDef(Kind.SYMBOLS, label = "?123", weight = 1.5f),
                    KeyDef(Kind.GLOBE, label = "🌐", weight = 1.2f),
                    KeyDef(Kind.MODE, label = "中", weight = 1.3f),
                    KeyDef(Kind.SPACE, label = "空白", weight = 5f),
                    KeyDef(Kind.ENTER, label = "⏎", weight = 2f),
                ),
            )
        }
        val out = mutableListOf<List<KeyDef>>()
        if (!english && used.any { it.length == 1 && it[0].isDigit() }) {
            out += chars("1234567890" + if ("-" in used) "-" else "")
        } else if (!english && showTones) {
            // tone N is typed with digit N in these schemes, as Shift+digit on a computer
            out += listOf("ˉ", "ˊ", "ˇ", "ˋ", "˙").mapIndexed { i, t -> KeyDef(Kind.TONE, (i + 1).toString(), t) }
        }
        out += chars("qwertyuiop")
        out += chars("asdfghjkl" + if (!english && ";" in used) ";" else "")
        val tail = if (english) "" else listOf(",", ".", "/").filter { it in used }.joinToString("")
        if (english) {
            // shift where phones have it; 中/英 moves to the bottom row
            out += listOf(KeyDef(Kind.SHIFT, label = "⇧", weight = 1.4f)) +
                chars("zxcvbnm") + KeyDef(Kind.DEL, label = "⌫", weight = 1.4f)
            out += listOf(
                KeyDef(Kind.SYMBOLS, label = "?123", weight = 1.4f),
                KeyDef(Kind.GLOBE, label = "🌐", weight = 1f),
                KeyDef(Kind.MODE, label = "英", weight = 1f),
                KeyDef(Kind.TEXT, ","),
                KeyDef(Kind.SPACE, label = "space", weight = 3f),
                KeyDef(Kind.TEXT, "."),
                KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
            )
            return out
        }
        out += listOf(KeyDef(Kind.MODE, label = "中", weight = 1.4f)) +
            chars("zxcvbnm$tail") + KeyDef(Kind.DEL, label = "⌫", weight = 1.4f)
        out += listOf(
            KeyDef(Kind.SYMBOLS, label = "?123", weight = 1.4f),
            KeyDef(Kind.GLOBE, label = "🌐", weight = 1f),
            KeyDef(Kind.TEXT, "，"),
            KeyDef(Kind.SPACE, label = "空白", weight = 4f),
            KeyDef(Kind.TEXT, "。"),
            KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
        )
        return out
    }

    private fun symbolRows(): List<List<KeyDef>> {
        fun texts(s: List<String>) = s.map { KeyDef(Kind.TEXT, it) }
        return listOf(
            texts("1234567890".map { it.toString() }),
            texts(listOf("，", "。", "？", "！", "、", "：", "；", "「", "」", "…")),
            listOf(KeyDef(Kind.LETTERS, label = "注", weight = 1.4f)) +
                texts(listOf("（", "）", "—", "～", "＠", "＃", "％", "＊")) + KeyDef(Kind.DEL, label = "⌫", weight = 1.4f),
            listOf(
                KeyDef(Kind.LETTERS, label = "ㄅㄆㄇ", weight = 1.4f),
                KeyDef(Kind.GLOBE, label = "🌐"),
                KeyDef(Kind.SPACE, label = "空白", weight = 5f),
                KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
            ),
        )
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        setMeasuredDimension(w, (rows.sumOf { heightOf(it).toDouble() }.toFloat() + gap * 2).toInt())
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(p.bg)
        rects.clear()
        // every row is laid out on the same unit width (the widest row), centred
        val units = rows.maxOf { r -> r.sumOf { it.weight.toDouble() } }.toFloat()
        val unit = (width - gap) / units
        var top = gap
        for (row in rows) {
            val rowUnits = row.sumOf { it.weight.toDouble() }.toFloat()
            // the tone row spans the full width like the others
            val w = if (row.firstOrNull()?.kind == Kind.TONE) units / row.size else 1f
            var x = gap / 2 + (units - rowUnits * w) * unit / 2
            val h = heightOf(row)
            for (k in row) {
                val kw = k.weight * w
                val r = RectF(x + gap / 2, top + gap / 2, x + kw * unit - gap / 2, top + h - gap / 2)
                rects += r to k
                drawKey(canvas, r, k)
                x += kw * unit
            }
            top += h
        }
    }

    private fun drawKey(c: Canvas, r: RectF, k: KeyDef) {
        val radius = 7 * dp
        fill.color = p.shadow
        c.drawRoundRect(RectF(r.left, r.top + 1.5f * dp, r.right, r.bottom + 1.5f * dp), radius, radius, fill)
        fill.color = when {
            k.kind == Kind.CHAR && k.value == wrongKey -> p.wrong
            k.kind == Kind.CHAR && k.value == hintKey -> p.right
            pressed === k -> p.keyDown
            k.kind == Kind.SHIFT && shift != Shift.OFF -> p.key
            k.kind == Kind.CHAR || k.kind == Kind.TEXT || k.kind == Kind.SPACE -> p.key
            else -> p.keyFn
        }
        c.drawRoundRect(r, radius, radius, fill)

        val cx = r.centerX()
        val lab = if (k.kind == Kind.CHAR && !english) labels[k.value] else null
        if (lab == null) {
            val label = when {
                k.kind == Kind.SHIFT -> if (shift == Shift.LOCK) "⇪" else "⇧"
                k.kind == Kind.CHAR && english && shift != Shift.OFF -> k.label.uppercase()
                else -> k.label
            }
            text.color = when {
                k.kind == Kind.TONE && !composing -> p.muted
                k.kind == Kind.SHIFT && shift == Shift.LOCK -> p.initial
                else -> p.ink
            }
            text.typeface = Typeface.DEFAULT
            text.textSize = when {
                k.kind == Kind.CHAR || k.kind == Kind.TONE -> 21 * sp
                label.length > 2 -> 14 * sp
                else -> 19 * sp
            }
            if (k.kind == Kind.TONE) {
                // tone marks sit high in the glyph box: centre their ink, not the line
                text.textSize = 28 * sp
                text.getTextBounds(label, 0, label.length, bounds)
                c.drawText(label, cx, r.centerY() - bounds.exactCenterY(), text)
            } else {
                c.drawText(label, cx, r.centerY() + text.textSize * 0.35f, text)
            }
            return
        }
        val (ini0, fin0) = lab
        if (zhuyinGrid && !ini0.contains(' ') && !fin0.contains(' ') && (ini0.isEmpty() || fin0.isEmpty())) {
            // one symbol per key: just the symbol, big and centred (tones in ink)
            val sym = ini0.ifEmpty { fin0 }
            val tone = sym in "ˉˊˇˋ˙"
            text.textAlign = Paint.Align.CENTER
            text.typeface = if (ini0.isNotEmpty()) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
            text.color = when {
                tone -> if (composing) p.ink else p.muted
                ini0.isNotEmpty() -> p.initial
                else -> p.final
            }
            text.textSize = (if (tone) 30 else 21) * sp
            text.getTextBounds(sym, 0, sym.length, bounds)
            c.drawText(sym, cx, r.centerY() - bounds.exactCenterY(), text)
            return
        }
        // letter in the corner; in the middle only what the next key types: the finals
        // after a first key, otherwise the initials (or, smaller and muted, the first
        // symbols of syllables without an initial: 自然碼 w → ㄨ)
        text.typeface = Typeface.DEFAULT
        text.textAlign = Paint.Align.LEFT
        text.color = p.muted
        text.textSize = 10 * sp
        c.drawText(k.value.uppercase(), r.left + 4 * dp, r.top + 11 * sp, text)
        text.textAlign = Paint.Align.CENTER
        val (ini, fin, zero) = lab
        val maxW = r.width() - 6 * dp
        fun centred(s: String, color: Int, bold: Boolean, size: Float, min: Float) {
            text.color = color
            text.typeface = if (bold) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
            text.textSize = size * sp
            while (text.measureText(s) > maxW && text.textSize > min * sp) text.textSize -= 0.5f * sp
            text.getTextBounds(s, 0, s.length, bounds)
            c.drawText(s, cx, r.centerY() + 3 * dp - bounds.exactCenterY(), text)
        }
        when {
            awaitingFinal -> if (fin.isNotEmpty()) centred(fin.replace(" ", "/"), p.final, false, 18f, 8f)
            ini.isNotEmpty() -> centred(ini.replace(" ", ""), p.initial, true, 22f, 12f)
            zero.isNotEmpty() -> centred(zero.replace(" ", ""), p.muted, false, 15f, 8f)
        }
    }

    private fun keyAt(x: Float, y: Float): KeyDef? {
        // nearest key, so gaps between keys still count
        var best: KeyDef? = null
        var bestD = Float.MAX_VALUE
        for ((r, k) in rects) {
            if (r.contains(x, y)) return k
            val dx = maxOf(r.left - x, 0f, x - r.right)
            val dy = maxOf(r.top - y, 0f, y - r.bottom)
            val d = dx * dx + dy * dy
            if (d < bestD) { bestD = d; best = k }
        }
        return if (bestD < (gap * 2) * (gap * 2)) best else null
    }

    private val repeatDelete = object : Runnable {
        override fun run() {
            listener(KeyDef(Kind.DEL))
            repeat.postDelayed(this, 60)
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                pressed = keyAt(e.x, e.y)
                performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                if (pressed?.kind == Kind.DEL) {
                    listener(pressed!!)
                    repeat.postDelayed(repeatDelete, 400)
                }
                invalidate()
            }
            MotionEvent.ACTION_MOVE -> {
                val k = keyAt(e.x, e.y)
                if (k !== pressed && pressed?.kind != Kind.DEL) { pressed = k; invalidate() }
            }
            MotionEvent.ACTION_UP -> {
                repeat.removeCallbacks(repeatDelete)
                val k = pressed
                pressed = null
                invalidate()
                if (k != null && k.kind != Kind.DEL) listener(k)
            }
            MotionEvent.ACTION_CANCEL -> {
                repeat.removeCallbacks(repeatDelete)
                pressed = null
                invalidate()
            }
        }
        return true
    }
}
