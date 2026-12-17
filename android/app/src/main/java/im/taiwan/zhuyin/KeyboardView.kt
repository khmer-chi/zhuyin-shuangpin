package im.taiwan.zhuyin

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import androidx.core.view.ViewCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.customview.widget.ExploreByTouchHelper

/** What a key does. SCHEME switches between the 雙拼 scheme and 注音（大千）; PAIR types both brackets. */
enum class Kind { CHAR, TEXT, PAIR, DEL, ENTER, SPACE, MODE, SYMBOLS, LETTERS, GLOBE, TONE, SHIFT, SCHEME }

/** English shift: off, the next letter only, or caps lock (double tap) */
enum class Shift { OFF, ONCE, LOCK }

/** Digits only fields get a 3×4 pad instead of the letters. */
enum class Numpad { NONE, NUMBER, PHONE, DATETIME }

/** Text fields that want @ or / next to space on the English keys. */
enum class Field { TEXT, EMAIL, URL }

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
    /** secondary text; dark enough on the ivory keys to read (about 5:1) */
    val muted = if (night) 0xFF9A9488.toInt() else 0xFF6F6A60.toInt()
    val initial = if (night) 0xFFF07A62.toInt() else 0xFFC8402C.toInt()
    val final = if (night) 0xFF86B6EA.toInt() else 0xFF2F6AAE.toInt()
    /** practice: key to press / wrong key */
    val right = if (night) 0xFF2E5A3A.toInt() else 0xFFCDE8C8.toInt()
    val wrong = if (night) 0xFF6A2A22.toInt() else 0xFFF4C7BE.toInt()
    /** shade behind the word being fixed in the composing text */
    val focus = if (night) 0x66F07A62 else 0x40C8402C
    /** practice: how well a key is known */
    val good = if (night) 0xFF5FB46E.toInt() else 0xFF3E8E4C.toInt()
    val fair = if (night) 0xFFD9B04A.toInt() else 0xFFB98A16.toInt()

    companion object {
        fun of(context: Context) = Palette(
            (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        )

        /** Pixels per sp, with the system font size capped at 130% so labels and candidates
         *  still fit their keys and bar. */
        fun sp(context: Context): Float {
            val m = context.resources.displayMetrics
            return m.density * minOf(context.resources.configuration.fontScale, 1.3f)
        }

        /** How much taller rows get for a larger font size (at most +18%). */
        fun rowScale(context: Context): Float =
            1f + (minOf(context.resources.configuration.fontScale, 1.3f) - 1f).coerceAtLeast(0f) * 0.6f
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
    var numpad = Numpad.NONE
        set(v) { if (v != field) { field = v; relayout() } }
    var field = Field.TEXT
        set(v) { if (v != field) { field = v; relayout() } }
    var shift = Shift.OFF
        set(v) { if (v != field) { field = v; invalidate() } }
    /** show the ˉ ˊ ˇ ˋ ˙ row (schemes whose tones are on 1–5) */
    var showTones = true
        set(v) { field = v; relayout() }
    /** 成對括號: one key for both brackets on the symbol keys */
    var pairKeys = false
        set(v) { if (v != field) { field = v; relayout() } }
    /** a long press on a PAIR key */
    var onPairLongPress: ((KeyDef) -> Unit)? = null
    /** the 雙拼 ↔ 注音 key: "注" (go to 注音) or "雙" (back to 雙拼); null: no such key */
    var schemeToggle: String? = null
        set(v) { if (v != field) { field = v; relayout() } }
    /** what ⏎ does in this field: 搜尋, 傳送, … or ⏎ for a new line */
    var enterLabel = "⏎"
        set(v) { if (v != field) { field = v; invalidate(); access.invalidateRoot() } }
    /** practice: the key to press (green) and a wrong key just pressed (red) */
    var hintKey: String? = null
        set(v) { field = v; invalidate() }
    var wrongKey: String? = null
        set(v) { field = v; invalidate() }
    /** practice: how well each key is known, -1 (often missed) … 1 (known); drawn as a bar */
    var proficiency: Map<String, Float>? = null
        set(v) { field = v; invalidate() }
    var haptics = true
    var sound = false

    /** tone keys only do something while a syllable is being typed */
    var composing = false
        set(v) { if (v != field) { field = v; invalidate() } }

    /** a first key waits for its second: the keys show only the finals, otherwise only the initials */
    var awaitingFinal = false
        set(v) { if (v != field) { field = v; invalidate(); access.invalidateRoot() } }

    /** after a first key: the keys that can follow it; the others are dimmed */
    var accepted: String? = null
        set(v) { if (v != field) { field = v; invalidate() } }

    private var rows: List<List<KeyDef>> = emptyList()
    private val rects = mutableListOf<Pair<RectF, KeyDef>>()
    private var laidOutWidth = -1
    private var pressed: KeyDef? = null
    /** a key that can't follow the first key, flashed red */
    private var rejected: String? = null
    private val repeat = Handler(Looper.getMainLooper())
    private var p = Palette.of(context)

    private val dp = resources.displayMetrics.density
    private val sp = Palette.sp(context)
    private val landscape get() = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    private val rowHeight get() = when {
        landscape -> 40 * dp
        numpad != Numpad.NONE -> 58 * dp * Palette.rowScale(context)
        else -> (if (zhuyinGrid) 52 else 56) * dp * Palette.rowScale(context)
    }
    private val toneRowHeight get() = (if (landscape) 32 else 40) * dp
    private fun heightOf(row: List<KeyDef>) = if (row.firstOrNull()?.kind == Kind.TONE) toneRowHeight else rowHeight
    private val gap = 5 * dp
    /** tablets: the keys stay phone-sized, centred */
    private val maxKeysWidth get() = if (resources.configuration.smallestScreenWidthDp >= 600) 640 * dp else Float.MAX_VALUE

    private val bounds = Rect()
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }

    private val access = KeyAccess()

    init {
        ViewCompat.setAccessibilityDelegate(this, access)
    }

    fun setLabels(lines: String) {
        labels = lines.lines().filter { it.isNotBlank() }.associate {
            val c = it.split('\t')
            c[0] to KeyLabel(c.getOrElse(1) { "" }, c.getOrElse(2) { "" }, c.getOrElse(3) { "" })
        }
        relayout()
    }

    /** The character keys on the keyboard now, for [accepted]. */
    fun charKeys(): String = rows.flatten().filter { it.kind == Kind.CHAR }.joinToString("") { it.value }

    /** A key that can't be typed now: a short buzz (if key vibration is on) and a red flash. */
    fun reject(key: Char) {
        if (haptics) {
            performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
        }
        rejected = key.toString()
        invalidate()
        repeat.postDelayed({ rejected = null; invalidate() }, 180)
    }

    private fun relayout() {
        p = Palette.of(context)
        rows = when {
            numpad != Numpad.NONE && !symbols -> numpadRows()
            symbols && english -> latinSymbolRows()
            symbols -> symbolRows()
            else -> letterRows()
        }
        laidOutWidth = -1
        requestLayout()
        invalidate()
        access.invalidateRoot()
    }

    /** 注音 layout (symbols on the digits): drawn as a phone Zhuyin keyboard, 11 aligned columns */
    private val zhuyinGrid get() = !english && !symbols && numpad == Numpad.NONE && labels.containsKey("1")

    private fun schemeKey(weight: Float) = schemeToggle?.let { listOf(KeyDef(Kind.SCHEME, label = it, weight = weight)) } ?: emptyList()

    private fun letterRows(): List<List<KeyDef>> {
        val used = labels.keys
        fun chars(s: String) = s.map { KeyDef(Kind.CHAR, it.toString()) }
        if (zhuyinGrid) {
            val toggle = schemeKey(1.2f)
            return listOf(
                chars("1234567890-"),
                chars("qwertyuiop") + KeyDef(Kind.TEXT, "，"),
                chars("asdfghjkl;") + KeyDef(Kind.TEXT, "。"),
                chars("zxcvbnm,./") + KeyDef(Kind.DEL, label = "⌫"),
                listOf(
                    KeyDef(Kind.SYMBOLS, label = "?123", weight = 1.5f),
                    KeyDef(Kind.GLOBE, label = "🌐", weight = 1.2f),
                ) + toggle + listOf(
                    KeyDef(Kind.MODE, label = "中", weight = 1.3f),
                    KeyDef(Kind.SPACE, label = "空白", weight = if (toggle.isEmpty()) 5f else 3.8f),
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
            // e-mail and web addresses: @ or / where the comma was
            val extra = when (field) {
                Field.EMAIL -> "@"
                Field.URL -> "/"
                Field.TEXT -> ","
            }
            out += listOf(
                KeyDef(Kind.SYMBOLS, label = "?123", weight = 1.4f),
                KeyDef(Kind.GLOBE, label = "🌐", weight = 1f),
                KeyDef(Kind.MODE, label = "英", weight = 1f),
                KeyDef(Kind.TEXT, extra),
                KeyDef(Kind.SPACE, label = "space", weight = 3f),
                KeyDef(Kind.TEXT, "."),
                KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
            )
            return out
        }
        out += listOf(KeyDef(Kind.MODE, label = "中", weight = 1.4f)) +
            chars("zxcvbnm$tail") + KeyDef(Kind.DEL, label = "⌫", weight = 1.4f)
        val toggle = schemeKey(1f)
        out += listOf(
            KeyDef(Kind.SYMBOLS, label = "?123", weight = 1.4f),
            KeyDef(Kind.GLOBE, label = "🌐", weight = 1f),
        ) + toggle + listOf(
            KeyDef(Kind.TEXT, "，"),
            KeyDef(Kind.SPACE, label = "空白", weight = if (toggle.isEmpty()) 4f else 3f),
            KeyDef(Kind.TEXT, "。"),
            KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
        )
        return out
    }

    /** 中文 symbols: full-width punctuation */
    private fun symbolRows(): List<List<KeyDef>> {
        fun texts(s: List<String>) = s.map { KeyDef(Kind.TEXT, it) }
        // two keys: a pair on each, or the first pair's opening and closing bracket
        fun brackets(a: String, b: String) =
            if (pairKeys) listOf(KeyDef(Kind.PAIR, a), KeyDef(Kind.PAIR, b)) else texts(a.map { it.toString() })
        return listOf(
            texts("1234567890".map { it.toString() }),
            texts(listOf("，", "。", "？", "！", "、", "：", "；")) + brackets("「」", "『』") + texts(listOf("…")),
            listOf(KeyDef(Kind.LETTERS, label = "注", weight = 1.4f)) +
                brackets("（）", "《》") + texts(listOf("—", "～", "＠", "＃", "％", "＊")) + KeyDef(Kind.DEL, label = "⌫", weight = 1.4f),
            listOf(
                KeyDef(Kind.LETTERS, label = "ㄅㄆㄇ", weight = 1.4f),
                KeyDef(Kind.GLOBE, label = "🌐"),
                KeyDef(Kind.SPACE, label = "空白", weight = 5f),
                KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
            ),
        )
    }

    /** English, e-mail, web and password fields: half-width symbols */
    private fun latinSymbolRows(): List<List<KeyDef>> {
        fun texts(s: String) = s.map { KeyDef(Kind.TEXT, it.toString()) }
        return listOf(
            texts("1234567890"),
            texts("@#$%&-_+=/"),
            texts("*!'\":;?()") + KeyDef(Kind.DEL, label = "⌫", weight = 1.4f),
            listOf(
                KeyDef(Kind.LETTERS, label = "ABC", weight = 1.4f),
                KeyDef(Kind.GLOBE, label = "🌐"),
                KeyDef(Kind.TEXT, ","),
                KeyDef(Kind.SPACE, label = "space", weight = 3.4f),
                KeyDef(Kind.TEXT, "."),
                KeyDef(Kind.ENTER, label = "⏎", weight = 1.6f),
            ),
        )
    }

    /** Number, phone and date fields: 3×4 digits, a column for ⌫ ⏎ and the field's extras */
    private fun numpadRows(): List<List<KeyDef>> {
        fun t(s: String) = KeyDef(Kind.TEXT, s)
        val (a, b, c, d) = when (numpad) {
            Numpad.PHONE -> listOf("+", "*", "#", " ")
            Numpad.DATETIME -> listOf(":", "/", "-", " ")
            else -> listOf("-", ",", ".", " ")
        }
        return listOf(
            listOf(t("1"), t("2"), t("3"), KeyDef(Kind.DEL, label = "⌫")),
            listOf(t("4"), t("5"), t("6"), t(a)),
            listOf(t("7"), t("8"), t("9"), KeyDef(Kind.SPACE, value = d, label = "空白")),
            listOf(t(b), t("0"), t(c), KeyDef(Kind.ENTER, label = "⏎")),
            // a way out: the full letter keyboard, or another input method
            listOf(KeyDef(Kind.LETTERS, label = "ABC", weight = 1.5f), KeyDef(Kind.GLOBE, label = "🌐", weight = 1.5f)),
        )
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        setMeasuredDimension(w, (rows.sumOf { heightOf(it).toDouble() }.toFloat() + gap * 2).toInt())
    }

    /** Place every key; rows on the same unit width (the widest row), centred. */
    private fun layoutKeys() {
        if (laidOutWidth == width && rects.isNotEmpty()) return
        laidOutWidth = width
        rects.clear()
        if (rows.isEmpty()) return
        val keysWidth = minOf(width.toFloat(), maxKeysWidth)
        val left = (width - keysWidth) / 2
        val units = rows.maxOf { r -> r.sumOf { it.weight.toDouble() } }.toFloat()
        val unit = (keysWidth - gap) / units
        var top = gap
        for (row in rows) {
            val rowUnits = row.sumOf { it.weight.toDouble() }.toFloat()
            // the tone row spans the full width like the others
            val w = if (row.firstOrNull()?.kind == Kind.TONE) units / row.size else 1f
            var x = left + gap / 2 + (units - rowUnits * w) * unit / 2
            val h = heightOf(row)
            for (k in row) {
                val kw = k.weight * w
                rects += RectF(x + gap / 2, top + gap / 2, x + kw * unit - gap / 2, top + h - gap / 2) to k
                x += kw * unit
            }
            top += h
        }
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(p.bg)
        layoutKeys()
        for ((r, k) in rects) drawKey(canvas, r, k)
    }

    private fun dimmed(k: KeyDef): Boolean {
        val ok = accepted ?: return false
        return awaitingFinal && k.kind == Kind.CHAR && k.value[0] !in ok
    }

    private fun drawKey(c: Canvas, r: RectF, k: KeyDef) {
        val radius = 7 * dp
        val dim = dimmed(k)
        fill.color = p.shadow
        fill.alpha = if (dim) 90 else 255
        c.drawRoundRect(RectF(r.left, r.top + 1.5f * dp, r.right, r.bottom + 1.5f * dp), radius, radius, fill)
        fill.color = when {
            k.kind == Kind.CHAR && (k.value == wrongKey || k.value == rejected) -> p.wrong
            k.kind == Kind.CHAR && k.value == hintKey -> p.right
            pressed === k -> p.keyDown
            dim -> p.keyFn
            k.kind == Kind.SHIFT && shift != Shift.OFF -> p.key
            k.kind == Kind.CHAR || k.kind == Kind.TEXT || k.kind == Kind.PAIR || k.kind == Kind.SPACE -> p.key
            else -> p.keyFn
        }
        c.drawRoundRect(r, radius, radius, fill)
        proficiency?.get(k.value)?.let { if (k.kind == Kind.CHAR) drawProficiency(c, r, it) }
        // the text of a key that can't follow the first key fades
        val alpha = if (dim) 80 else 255

        val cx = r.centerX()
        val lab = if (k.kind == Kind.CHAR && !english) labels[k.value] else null
        if (lab == null) {
            val label = when {
                k.kind == Kind.SHIFT -> if (shift == Shift.LOCK) "⇪" else "⇧"
                k.kind == Kind.ENTER -> enterLabel
                k.kind == Kind.CHAR && english && shift != Shift.OFF -> k.label.uppercase()
                else -> k.label
            }
            text.color = when {
                k.kind == Kind.TONE && !composing -> p.muted
                k.kind == Kind.SHIFT && shift == Shift.LOCK -> p.initial
                k.kind == Kind.SCHEME -> p.initial
                else -> p.ink
            }
            text.alpha = alpha
            text.typeface = if (k.kind == Kind.SCHEME) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
            text.textSize = when {
                k.kind == Kind.CHAR || k.kind == Kind.TONE -> 21 * sp
                numpad != Numpad.NONE && k.kind == Kind.TEXT -> 24 * sp
                label.length > 2 -> 14 * sp
                else -> 19 * sp
            }
            while (text.measureText(label) > r.width() - 4 * dp && text.textSize > 10 * sp) text.textSize -= 0.5f * sp
            if (k.kind == Kind.TONE) {
                // tone marks sit high in the glyph box: centre their ink, not the line
                text.textSize = 28 * sp
                text.getTextBounds(label, 0, label.length, bounds)
                c.drawText(label, cx, r.centerY() - bounds.exactCenterY(), text)
            } else {
                c.drawText(label, cx, r.centerY() + text.textSize * 0.35f, text)
            }
            text.alpha = 255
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
            text.alpha = alpha
            text.textSize = (if (tone) 30 else 21) * sp
            text.getTextBounds(sym, 0, sym.length, bounds)
            c.drawText(sym, cx, r.centerY() - bounds.exactCenterY(), text)
            text.alpha = 255
            return
        }
        // letter in the corner; in the middle only what the next key types: the finals
        // after a first key, otherwise the initials (or, smaller and muted, the first
        // symbols of syllables without an initial: 自然碼 w → ㄨ)
        text.typeface = Typeface.DEFAULT
        text.textAlign = Paint.Align.LEFT
        text.color = p.muted
        text.alpha = alpha
        text.textSize = 10 * sp
        c.drawText(k.value.uppercase(), r.left + 4 * dp, r.top + 11 * sp, text)
        text.textAlign = Paint.Align.CENTER
        val (ini, fin, zero) = lab
        val maxW = r.width() - 6 * dp
        fun centred(s: String, color: Int, bold: Boolean, size: Float, min: Float) {
            text.color = color
            text.alpha = alpha
            text.typeface = if (bold) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
            text.textSize = size * sp
            while (text.measureText(s) > maxW && text.textSize > min * sp) text.textSize -= 0.5f * sp
            text.getTextBounds(s, 0, s.length, bounds)
            c.drawText(s, cx, r.centerY() + 3 * dp - bounds.exactCenterY(), text)
        }
        when {
            awaitingFinal -> if (fin.isNotEmpty()) {
                val lines = fin.split(' ')
                if (lines.size == 1) centred(fin, p.final, false, 18f, 11f) else stacked(c, r, lines, alpha)
            }
            ini.isNotEmpty() -> centred(ini.replace(" ", ""), p.initial, true, 22f, 12f)
            zero.isNotEmpty() -> centred(zero.replace(" ", ""), p.muted, false, 15f, 11f)
        }
        text.alpha = 255
    }

    /** Several finals on one key: one per line, at least 11sp. */
    private fun stacked(c: Canvas, r: RectF, lines: List<String>, alpha: Int) {
        text.color = p.final
        text.alpha = alpha
        text.typeface = Typeface.DEFAULT
        text.textAlign = Paint.Align.CENTER
        val maxW = r.width() - 4 * dp
        val maxH = r.height() - 12 * sp
        text.textSize = 16 * sp
        fun fits() = lines.all { text.measureText(it) <= maxW } && text.textSize * 1.05f * lines.size <= maxH
        while (!fits() && text.textSize > 11 * sp) text.textSize -= 0.5f * sp
        val lineH = text.textSize * 1.05f
        val top = r.centerY() + 4 * dp - lineH * lines.size / 2
        lines.forEachIndexed { i, s ->
            c.drawText(s, r.centerX(), top + lineH * (i + 0.8f), text)
        }
    }

    private fun drawProficiency(c: Canvas, r: RectF, v: Float) {
        val w = (r.width() - 10 * dp) * ((v + 1) / 2).coerceIn(0.08f, 1f)
        fill.color = when {
            v >= 0.5f -> p.good
            v >= 0f -> p.fair
            else -> p.initial
        }
        c.drawRoundRect(RectF(r.left + 5 * dp, r.bottom - 5 * dp, r.left + 5 * dp + w, r.bottom - 2.5f * dp), 2 * dp, 2 * dp, fill)
    }

    private fun keyIndexAt(x: Float, y: Float): Int {
        layoutKeys()
        // nearest key, so gaps between keys still count
        var best = -1
        var bestD = Float.MAX_VALUE
        for ((i, pair) in rects.withIndex()) {
            val r = pair.first
            if (r.contains(x, y)) return i
            val dx = maxOf(r.left - x, 0f, x - r.right)
            val dy = maxOf(r.top - y, 0f, y - r.bottom)
            val d = dx * dx + dy * dy
            if (d < bestD) { bestD = d; best = i }
        }
        return if (bestD < (gap * 2) * (gap * 2)) best else -1
    }

    private fun keyAt(x: Float, y: Float): KeyDef? = keyIndexAt(x, y).takeIf { it >= 0 }?.let { rects[it].second }

    private val repeatDelete = object : Runnable {
        override fun run() {
            val wasComposing = composing
            listener(KeyDef(Kind.DEL))
            // the syllables being typed are gone: stop a moment before deleting sent text
            repeat.postDelayed(this, if (wasComposing && !composing) 300 else 60)
        }
    }

    /** the long press was taken: ignore the finger until it lifts */
    private var longPressed = false
    private val longPress = Runnable {
        val k = pressed ?: return@Runnable
        longPressed = true
        pressed = null
        invalidate()
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        onPairLongPress?.invoke(k)
    }

    private fun click(k: KeyDef) {
        if (haptics) performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        if (sound) {
            val fx = when (k.kind) {
                Kind.DEL -> AudioManager.FX_KEYPRESS_DELETE
                Kind.ENTER -> AudioManager.FX_KEYPRESS_RETURN
                Kind.SPACE -> AudioManager.FX_KEYPRESS_SPACEBAR
                else -> AudioManager.FX_KEYPRESS_STANDARD
            }
            (context.getSystemService(Context.AUDIO_SERVICE) as AudioManager).playSoundEffect(fx, -1f)
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                pressed = keyAt(e.x, e.y)
                pressed?.let { click(it) }
                if (pressed?.kind == Kind.DEL) {
                    listener(pressed!!)
                    repeat.postDelayed(repeatDelete, 400)
                }
                longPressed = false
                if (pressed?.kind == Kind.PAIR) repeat.postDelayed(longPress, ViewConfiguration.getLongPressTimeout().toLong())
                invalidate()
            }
            MotionEvent.ACTION_MOVE -> if (!longPressed) {
                val k = keyAt(e.x, e.y)
                if (k !== pressed && pressed?.kind != Kind.DEL) { repeat.removeCallbacks(longPress); pressed = k; invalidate() }
            }
            MotionEvent.ACTION_UP -> {
                repeat.removeCallbacks(repeatDelete)
                repeat.removeCallbacks(longPress)
                val k = pressed
                pressed = null
                invalidate()
                if (k != null && k.kind != Kind.DEL) listener(k)
            }
            MotionEvent.ACTION_CANCEL -> {
                repeat.removeCallbacks(repeatDelete)
                repeat.removeCallbacks(longPress)
                pressed = null
                invalidate()
            }
        }
        return true
    }

    override fun dispatchHoverEvent(event: MotionEvent): Boolean =
        access.dispatchHoverEvent(event) || super.dispatchHoverEvent(event)

    // ---- TalkBack: one virtual view per key ----

    private fun describe(k: KeyDef): String {
        val lab = if (k.kind == Kind.CHAR && !english) labels[k.value] else null
        val letter = if (k.value.length == 1 && k.value[0].isLetter()) k.value.uppercase() else k.value
        return when (k.kind) {
            Kind.CHAR -> when {
                english -> if (shift != Shift.OFF) "大寫 ${k.value.uppercase()}" else k.value
                lab == null -> k.value
                zhuyinGrid && !lab.initials.contains(' ') && !lab.finals.contains(' ') &&
                    (lab.initials.isEmpty() || lab.finals.isEmpty()) -> lab.initials.ifEmpty { lab.finals }
                awaitingFinal -> if (lab.finals.isNotEmpty()) {
                    "$letter，韻母" + lab.finals.replace(" ", "、") + if (dimmed(k)) "，不能接" else ""
                } else "$letter，不能接"
                lab.initials.isNotEmpty() -> "$letter，聲母" + lab.initials.replace(" ", "、")
                lab.zero.isNotEmpty() -> "$letter，" + lab.zero.replace(" ", "、")
                else -> letter
            }
            Kind.TEXT, Kind.PAIR -> SPOKEN[k.value] ?: k.value
            Kind.DEL -> "刪除"
            Kind.ENTER -> if (enterLabel == "⏎") "換行" else enterLabel
            Kind.SPACE -> "空白"
            Kind.MODE -> if (english) "切換中文" else "切換英文"
            Kind.SYMBOLS -> "符號"
            Kind.LETTERS -> if (english) "英文字母" else "注音鍵盤"
            Kind.GLOBE -> "切換輸入法"
            Kind.TONE -> "聲調 ${k.label}"
            Kind.SHIFT -> when (shift) { Shift.LOCK -> "大寫鎖定"; Shift.ONCE -> "大寫，已開"; Shift.OFF -> "大寫" }
            Kind.SCHEME -> if (k.label == "注") "切換到注音（大千）" else "切換回雙拼"
        }
    }

    private inner class KeyAccess : ExploreByTouchHelper(this@KeyboardView) {
        override fun getVirtualViewAt(x: Float, y: Float): Int {
            val i = keyIndexAt(x, y)
            return if (i >= 0) i else INVALID_ID
        }

        override fun getVisibleVirtualViews(ids: MutableList<Int>) {
            layoutKeys()
            ids.addAll(rects.indices)
        }

        override fun onPopulateNodeForVirtualView(id: Int, node: AccessibilityNodeInfoCompat) {
            layoutKeys()
            val pair = rects.getOrNull(id)
            if (pair == null) {
                node.contentDescription = ""
                node.setBoundsInParent(Rect(0, 0, 1, 1))
                return
            }
            val (r, k) = pair
            node.contentDescription = describe(k)
            node.className = "android.widget.Button"
            node.addAction(AccessibilityNodeInfoCompat.ACTION_CLICK)
            if (k.kind == Kind.PAIR) {
                node.addAction(AccessibilityNodeInfoCompat.AccessibilityActionCompat(AccessibilityNodeInfoCompat.ACTION_LONG_CLICK, "只打一邊"))
            }
            val b = Rect()
            r.roundOut(b)
            node.setBoundsInParent(b)
        }

        override fun onPerformActionForVirtualView(id: Int, action: Int, arguments: Bundle?): Boolean {
            val k = rects.getOrNull(id)?.second ?: return false
            if (action == AccessibilityNodeInfoCompat.ACTION_LONG_CLICK && k.kind == Kind.PAIR) {
                onPairLongPress?.invoke(k)
                return true
            }
            if (action != AccessibilityNodeInfoCompat.ACTION_CLICK) return false
            click(k)
            listener(k)
            invalidateVirtualView(id)
            return true
        }
    }

    companion object {
        val SPOKEN = mapOf(
            "，" to "逗號", "。" to "句號", "？" to "問號", "！" to "驚嘆號", "、" to "頓號", "：" to "冒號",
            "；" to "分號", "「" to "上引號", "」" to "下引號", "…" to "刪節號",
            "『" to "上雙引號", "』" to "下雙引號", "（" to "左括號", "）" to "右括號", "《" to "左書名號", "》" to "右書名號",
            "「」" to "一對引號", "『』" to "一對雙引號", "（）" to "一對括號", "《》" to "一對書名號",
            "," to "逗號", "." to "點", "@" to "小老鼠", "/" to "斜線", "-" to "減號", "_" to "底線",
            "+" to "加號", "*" to "星號", "#" to "井號", ":" to "冒號", ";" to "分號", "?" to "問號",
            "!" to "驚嘆號", "'" to "單引號", "\"" to "雙引號", "(" to "左括號", ")" to "右括號",
            "&" to "和號", "$" to "錢字號", "%" to "百分比", "=" to "等號", " " to "空白",
        )
    }
}
