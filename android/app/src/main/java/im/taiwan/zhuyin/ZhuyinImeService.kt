package im.taiwan.zhuyin

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.drawable.GradientDrawable
import android.inputmethodservice.InputMethodService
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.text.SpannableString
import android.text.Spanned
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.RelativeSizeSpan
import android.text.style.SuperscriptSpan
import android.text.style.UnderlineSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast

/**
 * The keyboard. Keys go to the Rust core; the preedit is shown as composing text in
 * the editor and the candidates in a strip above the keys. Physical keyboards work too.
 */
class ZhuyinImeService : InputMethodService() {
    private lateinit var keyboard: KeyboardView
    private lateinit var strip: LinearLayout
    private lateinit var stripScroll: HorizontalScrollView
    /** ‹ › : previous / next word of the sentence (Shift+Tab / Tab on a computer) */
    private lateinit var prevWord: TextView
    private lateinit var nextWord: TextView
    /** ▾: all the candidates in a grid over the keys */
    private lateinit var expandKey: TextView
    private lateinit var grid: ScrollView
    private lateinit var gridList: LinearLayout
    /** while nothing is being typed: a long press on ⇤ clears the text before the cursor,
     *  on ⇥ the text after it; the candidate bar then offers 復原 for [UNDO_MS] */
    private lateinit var clearBefore: TextView
    private lateinit var clearAfter: TextView
    private var cleared: CharSequence? = null
    /** the undo text was after the cursor */
    private var clearedAfter = false
    private val ui = Handler(Looper.getMainLooper())
    private val endUndo = Runnable { cleared = null; renderStrip() }
    /** when the candidates last went away: ⇤ ⇥ appear in their place, so ignore them a moment */
    private var candidatesGoneAt = 0L
    /** a short note in the empty candidate bar (長按清除, 已記住：…) */
    private var flash: String? = null
    private val endFlash = Runnable { flash = null; renderStrip() }
    /** learned words ("word\tzhuyin") before the last commit, to spot new ones */
    private var knownWords: Set<String>? = null
    /** 📋: the recent clips and 常用語, shown in place of the keys */
    private lateinit var clipKey: TextView
    private lateinit var panel: LinearLayout
    private lateinit var panelList: LinearLayout
    private lateinit var panelTabs: List<TextView>
    /** "已刪除・復原" at the bottom of the 📋 panel */
    private lateinit var panelUndo: TextView
    private var panelUndoAction: (() -> Unit)? = null
    private val endPanelUndo = Runnable { panelUndoAction = null; if (::panelUndo.isInitialized) panelUndo.visibility = View.GONE }
    private var phrasesTab = false
    private val clipboard by lazy { getSystemService(CLIPBOARD_SERVICE) as ClipboardManager }
    private val onCopy = ClipboardManager.OnPrimaryClipChangedListener { keepClip() }
    private var candidates: List<String> = emptyList()
    /** per candidate: 's' the whole sentence, 'l' a learned word, 'w' other */
    private var kinds = ""
    private var english = false
    /** when shift was last tapped, to turn a quick second tap into caps lock */
    private var lastShiftTap = 0L
    /** the scheme puts Zhuyin symbols on the digits and , . / ; - (注音 / 大千式) */
    private var digitLayout = false
    /** 成對括號: the pair just typed and the cursor's place in it, so one ⌫ takes both;
     *  gone once anything else is typed or the cursor moves */
    private var openPair: String? = null
    private var pairCursor = -1
    /** the app has reported the cursor in the pair (reports of earlier typing may still come before) */
    private var pairSeen = false
    /** key-up events to swallow because we handled their key-down */
    private val consumed = mutableSetOf<Int>()

    private val spPx get() = Palette.sp(this)
    private fun TextView.size(sp: Float) = setTextSize(TypedValue.COMPLEX_UNIT_PX, sp * spPx)
    private fun tap(v: View) {
        if (Prefs.haptics(this)) v.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
    }

    override fun onCreate() {
        super.onCreate()
        Native.ensure(this)
        clipboard.addPrimaryClipChangedListener(onCopy)
    }

    override fun onDestroy() {
        clipboard.removePrimaryClipChangedListener(onCopy)
        super.onDestroy()
    }

    /** Never the full-screen editor in landscape: the app stays visible above the keys. */
    override fun onEvaluateFullscreenMode() = false

    override fun onCreateInputView(): View {
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        strip = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        stripScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            setBackgroundColor(p.bg)
            addView(strip, ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT))
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f)
        }
        fun barKey(label: String, desc: String, width: Int, size: Float) = TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            size(size)
            setBackgroundColor(p.keyFn)
            contentDescription = desc
            layoutParams = LinearLayout.LayoutParams(width, ViewGroup.LayoutParams.MATCH_PARENT)
                .apply { marginStart = (1 * dp).toInt() }
        }
        fun arrow(label: String, delta: Int) = barKey(label, if (delta < 0) "上一個詞" else "下一個詞", (40 * dp).toInt(), 24f).apply {
            visibility = View.GONE
            setOnClickListener {
                tap(it)
                if (Native.moveFocus(delta)) refresh()
            }
        }
        prevWord = arrow("‹", -1)
        nextWord = arrow("›", 1)
        expandKey = barKey("▾", "展開所有候選字", (40 * dp).toInt(), 20f).apply {
            visibility = View.GONE
            setOnClickListener {
                tap(it)
                if (grid.visibility == View.VISIBLE) closeGrid() else openGrid()
            }
        }
        fun clearKey(after: Boolean) = barKey(
            if (after) "清後 ⇥" else "⇤ 清前",
            if (after) "清除游標後的文字，長按" else "清除游標前的文字，長按",
            ViewGroup.LayoutParams.WRAP_CONTENT, 15f,
        ).apply {
            setPadding((12 * dp).toInt(), 0, (12 * dp).toInt(), 0)
            // a tap does nothing but say how: these keys sit where the candidates were
            setOnClickListener {
                if (justLostCandidates()) return@setOnClickListener
                showFlash("長按才會清除" + if (after) "游標後的文字" else "游標前的文字")
            }
            setOnLongClickListener {
                if (justLostCandidates()) return@setOnLongClickListener true
                it.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                clearAround(after)
                true
            }
        }
        clearBefore = clearKey(false)
        clearAfter = clearKey(true)
        clipKey = barKey("📋", "剪貼簿與常用語", (46 * dp).toInt(), 18f).apply {
            setOnClickListener {
                tap(it)
                if (panel.visibility == View.VISIBLE) closePanel() else openPanel()
            }
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (46 * dp * Palette.rowScale(this@ZhuyinImeService)).toInt())
            addView(prevWord)
            addView(stripScroll)
            addView(nextWord)
            addView(expandKey)
            addView(clearBefore)
            addView(clearAfter)
            addView(clipKey)
        }
        keyboard = KeyboardView(this, ::onKey)
        keyboard.onPairLongPress = ::pickBracket
        applyScheme()
        panel = buildPanel(p, dp)
        gridList = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        grid = ScrollView(this).apply {
            setBackgroundColor(p.bg)
            visibility = View.GONE
            addView(gridList)
        }
        val keys = FrameLayout(this).apply {
            addView(keyboard)
            addView(panel)
            addView(grid)
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
            addView(bar)
            addView(keys)
            // Android 15+ draws the keyboard edge to edge: keep the keys clear of the
            // navigation bar, the IME's ⌄ / switch-keyboard buttons and side cutouts.
            setOnApplyWindowInsetsListener { v, insets ->
                val (l, r, b) = if (Build.VERSION.SDK_INT >= 30) {
                    val i = insets.getInsets(
                        // tappableElement: the IME's own ⌄ / switch-keyboard row, taller than the gesture handle
                        WindowInsets.Type.navigationBars() or WindowInsets.Type.tappableElement() or WindowInsets.Type.displayCutout(),
                    )
                    Triple(i.left, i.right, i.bottom)
                } else {
                    @Suppress("DEPRECATION")
                    Triple(insets.systemWindowInsetLeft, insets.systemWindowInsetRight, insets.systemWindowInsetBottom)
                }
                v.setPadding(l, 0, r, b)
                insets
            }
        }
    }

    /** Labels, digit layout and the 注/雙 key for the active scheme. */
    private fun applyScheme() {
        val id = Native.currentScheme()
        val labels = Native.keyLabels(id)
        keyboard.setLabels(labels)
        digitLayout = labels.lines().any { it.isNotEmpty() && it[0].isDigit() }
        keyboard.schemeToggle = if (id == Prefs.ZHUYIN) "雙" else "注"
    }

    override fun onStartInputView(info: EditorInfo, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        Native.reloadSettings() // the settings screen may have changed the scheme
        applyScheme()
        Native.cancel()
        if (!restarting) forgetCleared()
        openPair = null
        knownWords = null // 同步 may have brought words in
        closePanel()
        closeGrid()
        val cls = info.inputType and InputType.TYPE_MASK_CLASS
        val variation = info.inputType and InputType.TYPE_MASK_VARIATION
        val text = cls == InputType.TYPE_CLASS_TEXT
        val latinOnly = text && variation in setOf(
            InputType.TYPE_TEXT_VARIATION_PASSWORD, InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD, InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS, InputType.TYPE_TEXT_VARIATION_URI,
        )
        keyboard.numpad = when (cls) {
            InputType.TYPE_CLASS_NUMBER -> Numpad.NUMBER
            InputType.TYPE_CLASS_PHONE -> Numpad.PHONE
            InputType.TYPE_CLASS_DATETIME -> Numpad.DATETIME
            else -> Numpad.NONE
        }
        keyboard.field = when {
            text && variation in setOf(InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS, InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS) -> Field.EMAIL
            text && variation == InputType.TYPE_TEXT_VARIATION_URI -> Field.URL
            else -> Field.TEXT
        }
        english = latinOnly || keyboard.numpad != Numpad.NONE
        keyboard.english = english
        keyboard.shift = Shift.OFF
        keyboard.pairKeys = text && !latinOnly && Prefs.pairs(this)
        keyboard.showTones = Prefs.showTones(this)
        keyboard.haptics = Prefs.haptics(this)
        keyboard.sound = Prefs.sound(this)
        keyboard.symbols = false
        keyboard.enterLabel = enterLabel(info)
        refresh()
    }

    /** ⏎, or what the app says Enter does here. */
    private fun enterLabel(info: EditorInfo): String {
        val multiLine = info.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE != 0
        if (multiLine || info.imeOptions and EditorInfo.IME_FLAG_NO_ENTER_ACTION != 0) return "⏎"
        return when (info.imeOptions and EditorInfo.IME_MASK_ACTION) {
            EditorInfo.IME_ACTION_SEARCH -> "搜尋"
            EditorInfo.IME_ACTION_SEND -> "傳送"
            EditorInfo.IME_ACTION_GO -> "前往"
            EditorInfo.IME_ACTION_NEXT -> "下一個"
            EditorInfo.IME_ACTION_PREVIOUS -> "上一個"
            EditorInfo.IME_ACTION_DONE -> "完成"
            else -> "⏎"
        }
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        if (Native.isComposing()) {
            Native.cancel()
            currentInputConnection?.finishComposingText()
        }
        super.onFinishInputView(finishingInput)
    }

    override fun onUpdateSelection(
        oldSelStart: Int, oldSelEnd: Int, newSelStart: Int, newSelEnd: Int, candStart: Int, candEnd: Int,
    ) {
        super.onUpdateSelection(oldSelStart, oldSelEnd, newSelStart, newSelEnd, candStart, candEnd)
        if (newSelStart == pairCursor && newSelEnd == pairCursor) pairSeen = true else if (pairSeen) openPair = null
        // the user tapped elsewhere in the text: drop the composition
        if (Native.isComposing() && candStart == -1 && candEnd == -1) {
            Native.cancel()
            refresh()
        }
    }

    // ---- keys ----

    private fun onKey(k: KeyDef) {
        if (k.kind !in setOf(Kind.DEL, Kind.SHIFT, Kind.SYMBOLS, Kind.LETTERS)) openPair = null
        when (k.kind) {
            Kind.CHAR -> typeChar(k.value[0])
            Kind.TEXT -> { commitComposition(); commit(k.value) }
            Kind.PAIR -> typeBracket(k.value)
            Kind.DEL -> delete()
            // 注音: space is the first tone when the last syllable has none; otherwise it sends
            Kind.SPACE -> if (!Native.isComposing()) commit(" ") else if (Native.input(' '.code)) refresh() else commitComposition()
            Kind.ENTER -> if (Native.isComposing()) commitComposition() else enter()
            Kind.MODE -> {
                commitComposition()
                english = !english
                keyboard.english = english
                keyboard.shift = Shift.OFF
                renderStrip()
            }
            Kind.SHIFT -> {
                val now = SystemClock.uptimeMillis()
                keyboard.shift = when {
                    keyboard.shift == Shift.ONCE && now - lastShiftTap < 400 -> Shift.LOCK
                    keyboard.shift == Shift.OFF -> Shift.ONCE
                    else -> Shift.OFF
                }
                lastShiftTap = now
            }
            Kind.SYMBOLS -> keyboard.symbols = true
            Kind.LETTERS -> if (keyboard.numpad != Numpad.NONE && !keyboard.symbols) {
                keyboard.numpad = Numpad.NONE // leave the digit pad for the English letters
            } else {
                keyboard.symbols = false
            }
            Kind.GLOBE -> switchKeyboard()
            Kind.SCHEME -> toggleScheme()
            // ˉ ˊ ˇ ˋ ˙ after a syllable; ignored when there is nothing to put a tone on
            Kind.TONE -> if (Native.isComposing() && Native.input(k.value[0].code)) refresh()
        }
    }

    private fun typeChar(c: Char) {
        if (english) {
            commit(if (keyboard.shift != Shift.OFF) c.uppercaseChar().toString() else c.toString())
            if (keyboard.shift == Shift.ONCE) keyboard.shift = Shift.OFF
        } else if (Native.input(c.code)) {
            refresh()
        } else if (!Native.isComposing() && !c.isLetter()) {
            commit(c.toString())
        } else {
            // a key that can't continue the syllable: say so instead of doing nothing
            keyboard.reject(c)
        }
    }

    /** 雙拼 ↔ 注音（大千）, coming back to the 雙拼 scheme used before. */
    private fun toggleScheme() {
        commitComposition()
        val cur = Native.currentScheme()
        if (cur == Prefs.ZHUYIN) {
            Native.setScheme(Prefs.lastShuangpin(this))
        } else {
            Prefs.setLastShuangpin(this, cur)
            Native.setScheme(Prefs.ZHUYIN)
        }
        applyScheme()
        showFlash("已切換到「${schemeName()}」")
        refresh()
    }

    private fun delete() {
        if (Native.isComposing()) {
            Native.backspace()
            refresh()
        } else if (!deletePair()) {
            sendDownUpKeyEvents(KeyEvent.KEYCODE_DEL)
        }
    }

    /** A pair key, or only its closing bracket: see [Pairs.action]. */
    private fun typeBracket(key: String) {
        commitComposition()
        val ic = currentInputConnection ?: return
        when (Pairs.action(key, ic.getTextAfterCursor(1, 0))) {
            Pairs.Action.PAIR -> {
                ic.beginBatchEdit()
                ic.commitText(key.take(1), 1)
                ic.commitText(key.drop(1), 0) // 0: the cursor stays before it
                ic.endBatchEdit()
                pairCursor = cursor()
                pairSeen = false
                openPair = key.takeIf { pairCursor > 0 }
            }
            Pairs.Action.STEP -> {
                val at = cursor()
                // selected text, or the app doesn't say where the cursor is: type it
                if (at < 0 || !ic.setSelection(at + 1, at + 1)) commit(key.take(1))
            }
            Pairs.Action.SINGLE -> commit(key.take(1))
        }
    }

    /** Where the cursor is in the text; -1 when text is selected or the app doesn't say. */
    private fun cursor(): Int {
        val t = currentInputConnection?.getExtractedText(ExtractedTextRequest(), 0) ?: return -1
        return if (t.selectionStart < 0 || t.selectionStart != t.selectionEnd) -1 else t.startOffset + t.selectionStart
    }

    /** ⌫ right after typing a pair, with nothing in it yet: take both brackets. */
    private fun deletePair(): Boolean {
        val pair = openPair ?: return false
        openPair = null
        val ic = currentInputConnection ?: return false
        if (cursor() != pairCursor || ic.getTextBeforeCursor(1, 0)?.toString() != pair.take(1) ||
            ic.getTextAfterCursor(1, 0)?.toString() != pair.drop(1)
        ) return false
        return ic.deleteSurroundingText(1, 1)
    }

    /** Long press on a pair key: only one of the two brackets. */
    private fun pickBracket(k: KeyDef) {
        // on the key's side of the keyboard: quotes on the right, brackets on the left
        PopupMenu(this, keyboard, if (k.value[0] in "「『") Gravity.END else Gravity.START).apply {
            k.value.forEachIndexed { i, c ->
                menu.add(0, i, i, "只打 $c").contentDescription = "只打" + KeyboardView.SPOKEN[c.toString()]
            }
            setOnMenuItemClickListener { item ->
                openPair = null
                if (item.itemId == 0) { commitComposition(); commit(k.value.take(1)) } else typeBracket(k.value.drop(1))
                true
            }
            show()
        }
    }

    private fun justLostCandidates() = SystemClock.uptimeMillis() - candidatesGoneAt < 300

    /** Delete everything before (or after) the cursor, keeping it for 復原. */
    private fun clearAround(after: Boolean) {
        val ic = currentInputConnection ?: return
        val text = if (after) ic.getTextAfterCursor(100_000, 0) else ic.getTextBeforeCursor(100_000, 0)
        if (text.isNullOrEmpty()) {
            showFlash(if (after) "游標後沒有文字" else "游標前沒有文字")
            return
        }
        ic.beginBatchEdit()
        if (after) ic.deleteSurroundingText(0, text.length) else ic.deleteSurroundingText(text.length, 0)
        ic.endBatchEdit()
        cleared = text
        clearedAfter = after
        ui.removeCallbacks(endUndo)
        ui.postDelayed(endUndo, UNDO_MS)
        flash = null
        renderStrip()
    }

    /**
     * Put the cleared text back at the start (or end) of the field, where it came from,
     * keeping what was typed since and the cursor where it is.
     */
    private fun undoClear() {
        val text = cleared ?: return
        commitComposition()
        val ic = currentInputConnection ?: return forgetCleared()
        val before = ic.getTextBeforeCursor(100_000, 0)
        val after = ic.getTextAfterCursor(100_000, 0)
        if (before == null || after == null) {
            // the app doesn't say where the cursor is: can't put it back safely
            forgetCleared()
            showFlash("這個欄位沒辦法復原")
            return
        }
        val selected = ic.getSelectedText(0)?.length ?: 0
        val cursor = before.length
        ic.beginBatchEdit()
        if (clearedAfter) {
            val end = cursor + selected + after.length
            ic.setSelection(end, end)
            ic.commitText(text, 1)
            ic.setSelection(cursor, cursor + selected)
        } else {
            ic.setSelection(0, 0)
            ic.commitText(text, 1)
            ic.setSelection(cursor + text.length, cursor + text.length + selected)
        }
        ic.endBatchEdit()
        forgetCleared()
    }

    private fun forgetCleared() {
        ui.removeCallbacks(endUndo)
        cleared = null
        if (::strip.isInitialized) renderStrip()
    }

    private fun showFlash(msg: String) {
        flash = msg
        ui.removeCallbacks(endFlash)
        ui.postDelayed(endFlash, 2500)
        renderStrip()
    }

    private fun updateBarKeys() {
        if (!::clearBefore.isInitialized || !::grid.isInitialized) return
        val composing = Native.isComposing()
        clearBefore.visibility = if (composing) View.GONE else View.VISIBLE
        clearAfter.visibility = if (composing) View.GONE else View.VISIBLE
        clipKey.visibility = if (composing) View.GONE else View.VISIBLE
        expandKey.visibility = if (candidates.size > 1) View.VISIBLE else View.GONE
        expandKey.text = if (grid.visibility == View.VISIBLE) "▴" else "▾"
        expandKey.contentDescription = if (grid.visibility == View.VISIBLE) "收回候選字" else "展開所有候選字"
    }

    // ---- 📋 剪貼簿 / 常用語 ----

    /** Remember what was just copied, unless the app marked it sensitive (a password). */
    private fun keepClip() {
        if (!Prefs.keepClips(this)) return
        val clip = try { clipboard.primaryClip } catch (_: SecurityException) { null } ?: return
        val sensitive = clip.description.extras?.getBoolean(
            if (Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE"
        ) == true
        if (sensitive || clip.itemCount == 0) return
        val text = clip.getItemAt(0).coerceToText(this)?.toString() ?: return
        Clips.add(this, text)
    }

    private fun buildPanel(p: Palette, dp: Float): LinearLayout {
        fun tab(label: String, phrases: Boolean) = TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            size(15f)
            layoutParams = LinearLayout.LayoutParams(0, (40 * dp).toInt(), 1f)
            setOnClickListener { phrasesTab = phrases; renderPanel() }
        }
        panelTabs = listOf(tab("剪貼簿", false), tab("常用語", true))
        val back = TextView(this).apply {
            text = "⌨ 鍵盤"
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            size(15f)
            setBackgroundColor(p.keyFn)
            contentDescription = "回到鍵盤"
            setPadding((14 * dp).toInt(), 0, (14 * dp).toInt(), 0)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, (40 * dp).toInt())
            setOnClickListener { closePanel() }
        }
        panelList = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        panelUndo = TextView(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setTextColor(p.bg)
            setBackgroundColor(p.ink)
            size(15f)
            setPadding((16 * dp).toInt(), 0, (16 * dp).toInt(), 0)
            visibility = View.GONE
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (44 * dp).toInt())
            setOnClickListener {
                val action = panelUndoAction ?: return@setOnClickListener
                ui.removeCallbacks(endPanelUndo)
                endPanelUndo.run()
                action()
                renderPanel()
            }
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
            visibility = View.GONE
            addView(LinearLayout(this@ZhuyinImeService).apply {
                orientation = LinearLayout.HORIZONTAL
                panelTabs.forEach { addView(it) }
                addView(back)
            })
            addView(ScrollView(this@ZhuyinImeService).apply {
                layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)
                addView(panelList)
            })
            addView(panelUndo)
        }
    }

    /** "已刪除…・復原" for 5 seconds at the bottom of the panel. */
    private fun offerPanelUndo(msg: String, action: () -> Unit) {
        panelUndoAction = action
        panelUndo.text = "$msg　・　復原"
        panelUndo.contentDescription = "$msg，點兩下復原"
        panelUndo.visibility = View.VISIBLE
        ui.removeCallbacks(endPanelUndo)
        ui.postDelayed(endPanelUndo, 5000)
    }

    private fun openPanel() {
        commitComposition()
        closeGrid()
        keepClip() // in case it was copied while the keyboard was not running
        // the panel takes the keys' place, at the same height
        panel.layoutParams = FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, keyboard.height)
        panel.visibility = View.VISIBLE
        keyboard.visibility = View.INVISIBLE
        renderPanel()
    }

    private fun closePanel() {
        if (!::panel.isInitialized) return
        panel.visibility = View.GONE
        ui.removeCallbacks(endPanelUndo)
        endPanelUndo.run()
        keyboard.visibility = if (::grid.isInitialized && grid.visibility == View.VISIBLE) View.INVISIBLE else View.VISIBLE
    }

    private fun ago(t: Long): String {
        val min = ((System.currentTimeMillis() - t) / 60_000).toInt()
        return if (min < 1) "剛剛" else "$min 分鐘前"
    }

    private fun renderPanel() {
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        panelTabs.forEachIndexed { i, t ->
            val on = (i == 1) == phrasesTab
            t.isSelected = on
            t.setTextColor(if (on) p.initial else p.muted)
            t.setBackgroundColor(if (on) p.key else p.bg)
            t.contentDescription = t.text.toString() + if (on) "，已選取" else ""
        }
        panelList.removeAllViews()
        fun note(s: String) = panelList.addView(TextView(this).apply {
            text = s
            setTextColor(p.muted)
            size(14f)
            setPadding((16 * dp).toInt(), (12 * dp).toInt(), (16 * dp).toInt(), (12 * dp).toInt())
        })
        fun button(label: String, primary: Boolean, action: () -> Unit) = TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextColor(if (primary) p.bg else p.ink)
            size(15f)
            background = GradientDrawable().apply { cornerRadius = 8 * dp; setColor(if (primary) p.initial else p.keyFn) }
            setPadding((18 * dp).toInt(), 0, (18 * dp).toInt(), 0)
            minHeight = (44 * dp).toInt()
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, (44 * dp).toInt())
                .apply { setMargins((8 * dp).toInt(), (6 * dp).toInt(), 0, (6 * dp).toInt()) }
            setOnClickListener { tap(it); action() }
        }
        fun buttons(vararg b: TextView) = panelList.addView(LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding((8 * dp).toInt(), 0, (8 * dp).toInt(), 0)
            b.forEach { addView(it) }
        })

        if (!phrasesTab && !Prefs.clipsAsked(this)) {
            // the first 📋: ask before keeping anything that is copied
            note("要讓鍵盤記下你複製的文字，方便在這裡貼上嗎？\n只存在這台手機、1 小時後自動刪除，密碼等敏感內容不記。之後可在 App 的設定裡改。")
            buttons(
                button("好，記錄", true) { Prefs.setKeepClips(this, true); keepClip(); renderPanel() },
                button("不用", false) { Prefs.setKeepClips(this, false); renderPanel() },
            )
            return
        }

        fun small(label: String, desc: String, action: () -> Unit) = TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextColor(p.muted)
            size(18f)
            contentDescription = desc
            layoutParams = LinearLayout.LayoutParams((48 * dp).toInt(), ViewGroup.LayoutParams.MATCH_PARENT)
            setOnClickListener { tap(it); action() }
        }
        fun row(item: String, sub: String?, actions: List<TextView>) = panelList.addView(LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(p.key)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
                .apply { setMargins((6 * dp).toInt(), (4 * dp).toInt(), (6 * dp).toInt(), 0) }
            addView(LinearLayout(this@ZhuyinImeService).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = (44 * dp).toInt()
                setPadding((12 * dp).toInt(), (6 * dp).toInt(), (6 * dp).toInt(), (6 * dp).toInt())
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
                contentDescription = "貼上：$item" + (sub?.let { "，$it" } ?: "")
                addView(TextView(this@ZhuyinImeService).apply {
                    text = item
                    setTextColor(p.ink)
                    size(16f)
                    maxLines = 2
                    ellipsize = android.text.TextUtils.TruncateAt.END
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                })
                if (sub != null) addView(TextView(this@ZhuyinImeService).apply {
                    text = sub
                    setTextColor(p.muted)
                    size(12f)
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                })
                setOnClickListener {
                    tap(it)
                    commit(item)
                    closePanel()
                }
            })
            actions.forEach { addView(it) }
        })

        if (phrasesTab) {
            val phrases = Clips.phrases(this)
            buttons(button("＋ 新增常用語", false) { editPhrase(-1) })
            if (phrases.isEmpty()) note("還沒有常用語。\n按「＋ 新增常用語」，或在「剪貼簿」裡按 ☆ 把複製的文字存起來。")
            phrases.forEachIndexed { i, item ->
                row(item, null, listOf(
                    small("✎", "編輯：$item") { editPhrase(i) },
                    small("✕", "刪除：$item") {
                        Clips.removePhrase(this, item)
                        renderPanel()
                        offerPanelUndo("已刪除常用語") { Clips.insertPhrase(this, i, item) }
                    },
                ))
            }
            return
        }
        val clips = Clips.recentClips(this)
        if (clips.isEmpty()) {
            note(
                if (!Prefs.keepClips(this)) "沒有記錄複製的文字（可在 App 的設定裡打開）。"
                else "最近 1 小時沒有複製的文字。\n複製的內容只存在這台手機，1 小時後自動刪除。"
            )
            return
        }
        buttons(button("全部清除", false) {
            Clips.clearRecent(this)
            renderPanel()
            offerPanelUndo("已清除 ${clips.size} 筆") { Clips.restore(this, clips) }
        })
        val phrases = Clips.phrases(this).toSet()
        clips.forEach { clip ->
            val saved = clip.text in phrases
            row(clip.text, ago(clip.time), listOf(
                small(if (saved) "★" else "☆", if (saved) "已存成常用語" else "存成常用語") {
                    if (!saved) Clips.addPhrase(this, clip.text)
                    renderPanel()
                    if (!saved) offerPanelUndo("已存成常用語") { Clips.removePhrase(this, clip.text) }
                },
                small("✕", "刪除：${clip.text}") {
                    val removed = Clips.remove(this, clip.text)
                    renderPanel()
                    if (removed != null) offerPanelUndo("已刪除") { Clips.restore(this, listOf(removed)) }
                },
            ))
        }
    }

    /** Typing a phrase needs a text field: open the small editor (which uses this keyboard). */
    private fun editPhrase(index: Int) {
        closePanel()
        startActivity(Intent(this, PhraseEditActivity::class.java)
            .putExtra(PhraseEditActivity.EXTRA_INDEX, index)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    // ---- ▾ all candidates ----

    private fun openGrid() {
        if (candidates.isEmpty()) return
        closePanel()
        grid.layoutParams = FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, keyboard.height)
        grid.visibility = View.VISIBLE
        keyboard.visibility = View.INVISIBLE
        renderGrid()
        updateBarKeys()
    }

    private fun closeGrid() {
        if (!::grid.isInitialized || grid.visibility != View.VISIBLE) return
        grid.visibility = View.GONE
        if (panel.visibility != View.VISIBLE) keyboard.visibility = View.VISIBLE
        updateBarKeys()
    }

    /** Candidates in rows of four cells; longer words take two cells, a sentence the whole row. */
    private fun renderGrid() {
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        gridList.removeAllViews()
        var row: LinearLayout? = null
        var used = 0
        candidates.forEachIndexed { i, word ->
            val cells = when {
                kinds.getOrNull(i) == 's' || word.length > 4 -> 4
                word.length > 2 -> 2
                else -> 1
            }
            if (row == null || used + cells > 4) {
                row?.let { if (used < 4) it.addView(View(this), LinearLayout.LayoutParams(0, 1, (4 - used).toFloat())) }
                row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
                gridList.addView(row, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (52 * dp).toInt()))
                used = 0
            }
            row!!.addView(candidateView(i, word, p, dp, grid = true), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, cells.toFloat())
                .apply { setMargins((3 * dp).toInt(), (3 * dp).toInt(), (3 * dp).toInt(), (3 * dp).toInt()) })
            used += cells
        }
        row?.let { if (used < 4) it.addView(View(this), LinearLayout.LayoutParams(0, 1, (4 - used).toFloat())) }
    }

    private fun enter() {
        val info = currentInputEditorInfo
        val action = info?.imeOptions?.and(EditorInfo.IME_MASK_ACTION) ?: EditorInfo.IME_ACTION_NONE
        val multiLine = (info?.inputType ?: 0) and InputType.TYPE_TEXT_FLAG_MULTI_LINE != 0
        if (!multiLine && action != EditorInfo.IME_ACTION_NONE && action != EditorInfo.IME_ACTION_UNSPECIFIED &&
            (info?.imeOptions ?: 0) and EditorInfo.IME_FLAG_NO_ENTER_ACTION == 0
        ) {
            currentInputConnection?.performEditorAction(action)
        } else {
            sendKeyChar('\n')
        }
    }

    private fun switchKeyboard() {
        commitComposition()
        if (Build.VERSION.SDK_INT >= 28 && switchToNextInputMethod(false)) return
        (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
    }

    private fun commit(text: String) {
        openPair = null
        currentInputConnection?.commitText(text, 1)
    }

    private fun commitComposition() {
        if (!Native.isComposing()) return
        noticeLearned {
            val text = Native.commit()
            currentInputConnection?.commitText(text, 1)
        }
        refresh()
    }

    private fun pick(index: Int) {
        noticeLearned {
            val done = Native.select(index)
            if (done != null) currentInputConnection?.commitText(done, 1)
        }
        refresh()
    }

    private fun learnedWords(): Set<String> =
        Native.userWords(100_000).lineSequence().filter { it.isNotEmpty() }.map { it.substringBeforeLast('\t') }.toSet()

    /** Run a commit and, if it taught the engine a new word of two or more characters, say so. */
    private fun noticeLearned(commit: () -> Unit) {
        val before = knownWords ?: learnedWords()
        commit()
        val now = learnedWords()
        knownWords = now
        val new = (now - before).map { it.substringBefore('\t') }.filter { it.codePointCount(0, it.length) >= 2 }.distinct()
        if (new.isNotEmpty()) showFlash("已記住：" + new.take(3).joinToString("、"))
    }

    /** Show the preedit in the editor and the candidates in the strip. */
    private fun refresh() {
        val ic = currentInputConnection
        val pre = if (Native.isComposing()) Native.preedit() else ""
        val focus = if (pre.isEmpty()) -1L else Native.focusRange()
        val fStart = if (focus < 0) -1 else (focus shr 32).toInt()
        val fLen = if (focus < 0) 0 else (focus and 0xFFFFFFFFL).toInt()
        if (pre.isEmpty()) {
            ic?.setComposingText("", 1)
            ic?.finishComposingText()
        } else {
            // the whole sentence underlined, the word being fixed shaded (the computer's thick underline)
            val text = SpannableString(pre)
            text.setSpan(UnderlineSpan(), 0, pre.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            if (fStart >= 0 && fLen > 0 && fStart + fLen <= pre.length && fLen < pre.length) {
                text.setSpan(BackgroundColorSpan(Palette.of(this).focus), fStart, fStart + fLen, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
            ic?.setComposingText(text, 1)
        }
        if (::prevWord.isInitialized) {
            prevWord.visibility = if (fStart > 0) View.VISIBLE else View.GONE
            nextWord.visibility = if (fStart >= 0 && fStart + fLen < pre.length) View.VISIBLE else View.GONE
        }
        val had = candidates.isNotEmpty()
        candidates = if (pre.isEmpty()) emptyList() else Native.candidates(60).split('\n').filter { it.isNotEmpty() }
        kinds = if (candidates.isEmpty()) "" else Native.candidateKinds(60)
        if (had && candidates.isEmpty()) candidatesGoneAt = SystemClock.uptimeMillis()
        if (::keyboard.isInitialized) {
            keyboard.composing = pre.isNotEmpty()
            val awaiting = Native.awaitingFinal()
            keyboard.accepted = if (awaiting) Native.acceptedKeys(keyboard.charKeys()) else null
            keyboard.awaitingFinal = awaiting
        }
        if (::strip.isInitialized) {
            if (candidates.isEmpty()) closeGrid() else if (grid.visibility == View.VISIBLE) renderGrid()
            renderStrip()
        }
    }

    private fun candidateView(i: Int, word: String, p: Palette, dp: Float, grid: Boolean) = TextView(this).apply {
        val kind = kinds.getOrNull(i) ?: 'w'
        text = if (kind == 'l') {
            // learned: a small dot at the top right
            SpannableString("$word•").apply {
                val n = word.length
                setSpan(SuperscriptSpan(), n, n + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                setSpan(RelativeSizeSpan(0.6f), n, n + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                setSpan(ForegroundColorSpan(p.final), n, n + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        } else word
        setTextColor(if (kind == 's') p.initial else p.ink)
        size(20f)
        gravity = Gravity.CENTER
        isSingleLine = true
        contentDescription = word + when (kind) { 's' -> "，整句"; 'l' -> "，學過的詞"; else -> "" }
        if (kind == 's') {
            // the whole sentence: framed, not only red
            background = GradientDrawable().apply {
                cornerRadius = 6 * dp
                setStroke((1.5f * dp).toInt(), p.initial)
                setColor(p.key)
            }
        } else if (grid) {
            background = GradientDrawable().apply { cornerRadius = 6 * dp; setColor(p.key) }
        }
        if (grid) {
            ellipsize = android.text.TextUtils.TruncateAt.START
        } else {
            setPadding((12 * dp).toInt(), (4 * dp).toInt(), (12 * dp).toInt(), (4 * dp).toInt())
            // a long sentence (the first candidate, and the same with ？ or ！ after it)
            // keeps the other words in view: its beginning gives way, the end just typed stays
            maxWidth = (resources.displayMetrics.widthPixels * 0.6).toInt()
            ellipsize = android.text.TextUtils.TruncateAt.START
        }
        setOnClickListener {
            tap(it)
            closeGrid()
            pick(i)
        }
        // long press: forget a wrongly learned word (Option + digit on a computer)
        setOnLongClickListener { v ->
            v.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            PopupMenu(this@ZhuyinImeService, v).apply {
                // the whole sentence is never a learned word: nothing to forget
                menu.add(0, 1, 0, if (kind == 's') "整句不用忘記" else "忘記這個詞「$word」").isEnabled = kind != 's'
                menu.add(0, 2, 1, "取消")
                setOnMenuItemClickListener { item ->
                    if (item.itemId == 1) {
                        val msg = if (Native.forget(i)) "已忘記「$word」，以後不會優先出現"
                        else "「$word」不是學來的詞，不用忘記"
                        knownWords = null
                        Toast.makeText(this@ZhuyinImeService, msg, Toast.LENGTH_SHORT).show()
                        refresh()
                    }
                    true
                }
                show()
            }
            true
        }
    }

    private fun renderStrip() {
        if (!::strip.isInitialized) return
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        strip.removeAllViews()
        if (candidates.isEmpty()) {
            val undo = cleared
            val msg = flash
            strip.addView(TextView(this).apply {
                setTextColor(p.muted)
                size(14f)
                gravity = Gravity.CENTER_VERTICAL
                setPadding((14 * dp).toInt(), 0, (14 * dp).toInt(), 0)
                when {
                    msg != null -> text = msg
                    undo != null -> {
                        val n = undo.toString().let { it.codePointCount(0, it.length) }
                        text = "已清除 $n 字・"
                    }
                    else -> text = if (english) "English" else "注音雙拼 · " + schemeName()
                }
            }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT))
            if (msg == null && undo != null) {
                strip.addView(TextView(this).apply {
                    text = "↶ 復原"
                    setTextColor(p.initial)
                    size(16f)
                    gravity = Gravity.CENTER
                    contentDescription = "復原剛才清除的文字"
                    background = GradientDrawable().apply { cornerRadius = 6 * dp; setColor(p.key) }
                    setPadding((14 * dp).toInt(), 0, (14 * dp).toInt(), 0)
                    setOnClickListener { tap(it); undoClear() }
                }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT)
                    .apply { setMargins(0, (6 * dp).toInt(), 0, (6 * dp).toInt()) })
            }
        }
        candidates.forEachIndexed { i, word ->
            val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT)
            if (kinds.getOrNull(i) == 's') lp.setMargins((4 * dp).toInt(), (5 * dp).toInt(), (4 * dp).toInt(), (5 * dp).toInt())
            strip.addView(candidateView(i, word, p, dp, grid = false), lp)
            if (kinds.getOrNull(i) == 's' && i + 1 < candidates.size) {
                // a line between the sentence and the single words
                strip.addView(View(this).apply { setBackgroundColor(p.keyFn) },
                    LinearLayout.LayoutParams((1.5f * dp).toInt(), ViewGroup.LayoutParams.MATCH_PARENT)
                        .apply { setMargins((4 * dp).toInt(), (10 * dp).toInt(), (4 * dp).toInt(), (10 * dp).toInt()) })
            }
        }
        stripScroll.scrollTo(0, 0)
        updateBarKeys()
    }

    private fun schemeName(): String {
        val id = Native.currentScheme()
        return Native.schemes().lines().firstOrNull { it.startsWith("$id\t") }?.substringAfter('\t') ?: id
    }

    // ---- physical keyboard (and `adb shell input text`) ----

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (keyCode == KeyEvent.KEYCODE_DEL && event.hasNoModifiers() && deletePair()) {
            consumed += keyCode
            return true
        }
        if (!KeyEvent.isModifierKey(keyCode)) openPair = null
        if (english || event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) {
            return super.onKeyDown(keyCode, event)
        }
        val composing = Native.isComposing()
        val ch = event.unicodeChar.toChar()
        val handled = when {
            keyCode == KeyEvent.KEYCODE_DEL && composing -> { delete(); true }
            keyCode == KeyEvent.KEYCODE_SPACE && composing -> {
                // 注音: the first tone while the last syllable has none
                if (Native.input(' '.code)) refresh() else commitComposition()
                true
            }
            keyCode == KeyEvent.KEYCODE_ENTER && composing -> { commitComposition(); true }
            // 注音 layout: digits and , . / ; - are symbols; Shift + digit picks
            digitLayout && !event.isShiftPressed && ch in "1234567890,./;-" && Native.input(ch.code) -> {
                refresh(); true
            }
            digitLayout && composing && event.isShiftPressed && ch in "!@#$%^&*(" -> {
                val i = "!@#$%^&*(".indexOf(ch)
                if (i < candidates.size) pick(i)
                true
            }
            keyCode == KeyEvent.KEYCODE_ESCAPE && composing -> { Native.cancel(); refresh(); true }
            !digitLayout && composing && ch in '1'..'9' && !event.isShiftPressed && candidates.isNotEmpty() -> {
                val i = ch - '1'
                if (i < candidates.size) pick(i)
                true
            }
            !digitLayout && composing && event.isShiftPressed && ch in "!@#$%" -> {
                // Shift + 1..5 on a US layout: tone
                if (Native.input("12345"["!@#$%".indexOf(ch)].code)) refresh()
                true
            }
            ch in 'a'..'z' || ch in 'A'..'Z' -> {
                if (Native.input(ch.lowercaseChar().code)) refresh()
                else if (!composing) return super.onKeyDown(keyCode, event)
                true
            }
            else -> false
        }
        if (handled) {
            consumed += keyCode
            return true
        }
        if (composing && event.unicodeChar != 0) commitComposition()
        return super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (consumed.remove(keyCode)) return true
        return super.onKeyUp(keyCode, event)
    }

    companion object {
        /** how long 復原 stays after ⇤ / ⇥ */
        const val UNDO_MS = 10_000L
    }
}
