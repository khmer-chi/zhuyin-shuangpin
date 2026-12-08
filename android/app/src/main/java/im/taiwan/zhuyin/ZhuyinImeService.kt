package im.taiwan.zhuyin

import android.content.ClipDescription
import android.content.ClipboardManager
import android.inputmethodservice.InputMethodService
import android.os.Build
import android.text.SpannableString
import android.text.Spanned
import android.text.style.BackgroundColorSpan
import android.text.style.UnderlineSpan
import android.view.HapticFeedbackConstants
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.WindowInsets
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.LinearLayout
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
    /** while nothing is being typed: ⇤ clears the text before the cursor, ⇥ the text after it;
     *  for a few seconds after, the key pressed turns into ↶ and puts it back */
    private lateinit var clearBefore: TextView
    private lateinit var clearAfter: TextView
    private var cleared: CharSequence? = null
    /** the undo text was after the cursor */
    private var clearedAfter = false
    private val undoTimeout = android.os.Handler(android.os.Looper.getMainLooper())
    private val endUndo = Runnable { cleared = null; updateClearKey() }
    /** 📋: the recent clips and 常用語, shown in place of the keys */
    private lateinit var clipKey: TextView
    private lateinit var panel: LinearLayout
    private lateinit var panelList: LinearLayout
    private lateinit var panelTabs: List<TextView>
    private var phrasesTab = false
    private val clipboard by lazy { getSystemService(CLIPBOARD_SERVICE) as ClipboardManager }
    private val onCopy = ClipboardManager.OnPrimaryClipChangedListener { keepClip() }
    private var candidates: List<String> = emptyList()
    private var english = false
    /** when shift was last tapped, to turn a quick second tap into caps lock */
    private var lastShiftTap = 0L
    /** the scheme puts Zhuyin symbols on the digits and , . / ; - (注音 / 大千式) */
    private var digitLayout = false
    /** key-up events to swallow because we handled their key-down */
    private val consumed = mutableSetOf<Int>()

    override fun onCreate() {
        super.onCreate()
        Native.ensure(this)
        clipboard.addPrimaryClipChangedListener(onCopy)
    }

    override fun onDestroy() {
        clipboard.removePrimaryClipChangedListener(onCopy)
        super.onDestroy()
    }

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
            addView(strip)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f)
        }
        fun arrow(label: String, delta: Int) = TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 24f)
            setBackgroundColor(p.keyFn)
            layoutParams = LinearLayout.LayoutParams((40 * dp).toInt(), ViewGroup.LayoutParams.MATCH_PARENT)
            contentDescription = if (delta < 0) "上一個詞" else "下一個詞"
            visibility = View.GONE
            setOnClickListener {
                if (Native.moveFocus(delta)) refresh()
            }
        }
        prevWord = arrow("‹", -1)
        nextWord = arrow("›", 1)
        fun clearKey(after: Boolean) = TextView(this).apply {
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setBackgroundColor(p.keyFn)
            setPadding((12 * dp).toInt(), 0, (12 * dp).toInt(), 0)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT)
                .apply { marginStart = (1 * dp).toInt() }
            setOnClickListener {
                it.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                if (cleared != null) undoClear() else clearAround(after)
            }
        }
        clearBefore = clearKey(false)
        clearAfter = clearKey(true)
        clipKey = TextView(this).apply {
            text = "📋"
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            setBackgroundColor(p.keyFn)
            contentDescription = "剪貼簿與常用語"
            layoutParams = LinearLayout.LayoutParams((46 * dp).toInt(), ViewGroup.LayoutParams.MATCH_PARENT)
                .apply { marginStart = (1 * dp).toInt() }
            setOnClickListener {
                it.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                if (panel.visibility == View.VISIBLE) closePanel() else openPanel()
            }
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (46 * dp).toInt())
            addView(prevWord)
            addView(stripScroll)
            addView(nextWord)
            addView(clearBefore)
            addView(clearAfter)
            addView(clipKey)
        }
        keyboard = KeyboardView(this, ::onKey)
        keyboard.setLabels(Native.keyLabels(Native.currentScheme()))
        panel = buildPanel(p, dp)
        val keys = FrameLayout(this).apply {
            addView(keyboard)
            addView(panel)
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

    override fun onStartInputView(info: EditorInfo, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        Native.reloadSettings() // the settings screen may have changed the scheme
        val labels = Native.keyLabels(Native.currentScheme())
        keyboard.setLabels(labels)
        digitLayout = labels.lines().any { it.isNotEmpty() && it[0].isDigit() }
        Native.cancel()
        forgetCleared()
        closePanel()
        val cls = info.inputType and InputType.TYPE_MASK_CLASS
        val variation = info.inputType and InputType.TYPE_MASK_VARIATION
        val latinOnly = cls == InputType.TYPE_CLASS_TEXT && variation in setOf(
            InputType.TYPE_TEXT_VARIATION_PASSWORD, InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD, InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_URI,
        )
        english = latinOnly
        keyboard.english = english
        keyboard.showTones = Prefs.showTones(this)
        keyboard.symbols = cls == InputType.TYPE_CLASS_NUMBER || cls == InputType.TYPE_CLASS_PHONE
        refresh()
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
        // the user tapped elsewhere in the text: drop the composition
        if (Native.isComposing() && candStart == -1 && candEnd == -1) {
            Native.cancel()
            refresh()
        }
    }

    // ---- keys ----

    private fun onKey(k: KeyDef) {
        // typing anything else ends the chance to undo a clear
        if (cleared != null && k.kind != Kind.SHIFT && k.kind != Kind.SYMBOLS && k.kind != Kind.LETTERS) forgetCleared()
        when (k.kind) {
            Kind.CHAR -> typeChar(k.value[0])
            Kind.TEXT -> { commitComposition(); commit(k.value) }
            Kind.DEL -> delete()
            // 注音: space is the first tone when the last syllable has none; otherwise it sends
            Kind.SPACE -> if (!Native.isComposing()) commit(" ") else if (Native.input(' '.code)) refresh() else commitComposition()
            Kind.ENTER -> if (Native.isComposing()) commitComposition() else enter()
            Kind.MODE -> {
                commitComposition()
                english = !english
                keyboard.english = english
                keyboard.shift = Shift.OFF
            }
            Kind.SHIFT -> {
                val now = android.os.SystemClock.uptimeMillis()
                keyboard.shift = when {
                    keyboard.shift == Shift.ONCE && now - lastShiftTap < 400 -> Shift.LOCK
                    keyboard.shift == Shift.OFF -> Shift.ONCE
                    else -> Shift.OFF
                }
                lastShiftTap = now
            }
            Kind.SYMBOLS -> keyboard.symbols = true
            Kind.LETTERS -> keyboard.symbols = false
            Kind.GLOBE -> switchKeyboard()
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
        }
        // a letter that can't continue the syllable is ignored
    }

    private fun delete() {
        if (Native.isComposing()) {
            Native.backspace()
            refresh()
        } else {
            sendDownUpKeyEvents(KeyEvent.KEYCODE_DEL)
        }
    }

    /** Delete everything before (or after) the cursor, keeping it for ↶. */
    private fun clearAround(after: Boolean) {
        val ic = currentInputConnection ?: return
        val text = if (after) ic.getTextAfterCursor(100_000, 0) else ic.getTextBeforeCursor(100_000, 0)
        if (text.isNullOrEmpty()) {
            Toast.makeText(this, if (after) "游標後沒有文字" else "游標前沒有文字", Toast.LENGTH_SHORT).show()
            return
        }
        ic.beginBatchEdit()
        if (after) ic.deleteSurroundingText(0, text.length) else ic.deleteSurroundingText(text.length, 0)
        ic.endBatchEdit()
        cleared = text
        clearedAfter = after
        undoTimeout.removeCallbacks(endUndo)
        undoTimeout.postDelayed(endUndo, 5000)
        updateClearKey()
    }

    private fun undoClear() {
        val text = cleared ?: return
        // text from after the cursor goes back with the cursor in front of it
        currentInputConnection?.commitText(text, if (clearedAfter) 0 else 1)
        forgetCleared()
    }

    private fun forgetCleared() {
        undoTimeout.removeCallbacks(endUndo)
        cleared = null
        updateClearKey()
    }

    private fun updateClearKey() {
        if (!::clearBefore.isInitialized) return
        val composing = Native.isComposing()
        val undo = cleared != null
        // while undo is possible only the key that cleared shows, as ↶
        clearBefore.text = if (undo) "↶ 復原" else "⇤ 清前"
        clearBefore.contentDescription = if (undo) "復原剛才清除的文字" else "清除游標前的文字"
        // the other key keeps its place, so ↶ stays under the finger
        clearBefore.visibility = when { composing -> View.GONE; undo && clearedAfter -> View.INVISIBLE; else -> View.VISIBLE }
        clearAfter.text = if (undo) "↶ 復原" else "清後 ⇥"
        clearAfter.contentDescription = if (undo) "復原剛才清除的文字" else "清除游標後的文字"
        clearAfter.visibility = when { composing -> View.GONE; undo && !clearedAfter -> View.INVISIBLE; else -> View.VISIBLE }
        clipKey.visibility = if (composing) View.GONE else View.VISIBLE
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
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            layoutParams = LinearLayout.LayoutParams(0, (40 * dp).toInt(), 1f)
            setOnClickListener { phrasesTab = phrases; renderPanel() }
        }
        panelTabs = listOf(tab("剪貼簿", false), tab("常用語", true))
        val back = TextView(this).apply {
            text = "⌨ 鍵盤"
            gravity = Gravity.CENTER
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setBackgroundColor(p.keyFn)
            setPadding((14 * dp).toInt(), 0, (14 * dp).toInt(), 0)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, (40 * dp).toInt())
            setOnClickListener { closePanel() }
        }
        panelList = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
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
        }
    }

    private fun openPanel() {
        commitComposition()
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
        keyboard.visibility = View.VISIBLE
    }

    private fun renderPanel() {
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        panelTabs.forEachIndexed { i, t ->
            val on = (i == 1) == phrasesTab
            t.setTextColor(if (on) p.initial else p.muted)
            t.setBackgroundColor(if (on) p.key else p.bg)
        }
        panelList.removeAllViews()
        val items = if (phrasesTab) Clips.phrases(this) else Clips.recent(this)
        if (items.isEmpty()) {
            panelList.addView(TextView(this).apply {
                text = when {
                    phrasesTab -> "還沒有常用語。\n在「剪貼簿」裡按 ☆，就能把複製的文字存成常用語。"
                    !Prefs.keepClips(this@ZhuyinImeService) -> "沒有記錄複製的文字（可在 App 的設定裡打開）。"
                    else -> "最近 1 小時沒有複製的文字。\n複製的內容只存在這台手機，1 小時後自動刪除。"
                }
                setTextColor(p.muted)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
                setPadding((16 * dp).toInt(), (16 * dp).toInt(), (16 * dp).toInt(), (16 * dp).toInt())
            })
        }
        fun small(label: String, desc: String, action: () -> Unit) = TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextColor(p.muted)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            contentDescription = desc
            layoutParams = LinearLayout.LayoutParams((48 * dp).toInt(), ViewGroup.LayoutParams.MATCH_PARENT)
            setOnClickListener { action() }
        }
        items.forEach { item ->
            panelList.addView(LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                setBackgroundColor(p.key)
                layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
                    .apply { setMargins((6 * dp).toInt(), (4 * dp).toInt(), (6 * dp).toInt(), 0) }
                addView(TextView(this@ZhuyinImeService).apply {
                    text = item
                    setTextColor(p.ink)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                    maxLines = 2
                    ellipsize = android.text.TextUtils.TruncateAt.END
                    minHeight = (44 * dp).toInt()
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding((12 * dp).toInt(), (6 * dp).toInt(), (6 * dp).toInt(), (6 * dp).toInt())
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
                    contentDescription = "貼上：$item"
                    setOnClickListener {
                        it.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                        commit(item)
                        closePanel()
                    }
                })
                if (!phrasesTab) addView(small("☆", "存成常用語") {
                    val added = Clips.addPhrase(this@ZhuyinImeService, item)
                    Toast.makeText(this@ZhuyinImeService, if (added) "已存成常用語" else "常用語裡已經有了", Toast.LENGTH_SHORT).show()
                })
                addView(small("✕", "刪除") {
                    if (phrasesTab) Clips.removePhrase(this@ZhuyinImeService, item) else Clips.remove(this@ZhuyinImeService, item)
                    renderPanel()
                })
            })
        }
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
        currentInputConnection?.commitText(text, 1)
    }

    private fun commitComposition() {
        if (!Native.isComposing()) return
        val text = Native.commit()
        currentInputConnection?.commitText(text, 1)
        refresh()
    }

    private fun pick(index: Int) {
        val done = Native.select(index)
        if (done != null) {
            currentInputConnection?.commitText(done, 1)
        }
        refresh()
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
        candidates = if (pre.isEmpty()) emptyList() else Native.candidates(60).split('\n').filter { it.isNotEmpty() }
        if (::keyboard.isInitialized) {
            keyboard.composing = pre.isNotEmpty()
            keyboard.awaitingFinal = Native.awaitingFinal()
        }
        if (::strip.isInitialized) renderStrip()
        updateClearKey()
    }

    private fun renderStrip() {
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        strip.removeAllViews()
        if (candidates.isEmpty()) {
            strip.addView(TextView(this).apply {
                text = if (english) "English" else "注音雙拼 · " + schemeName()
                setTextColor(p.muted)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                setPadding((14 * dp).toInt(), 0, 0, 0)
            })
        }
        candidates.forEachIndexed { i, word ->
            strip.addView(TextView(this).apply {
                text = word
                setTextColor(if (i == 0) p.initial else p.ink)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
                setPadding((14 * dp).toInt(), (6 * dp).toInt(), (14 * dp).toInt(), (6 * dp).toInt())
                // a long sentence (the first candidate) keeps the other words in view: its
                // beginning gives way, the end just typed stays
                isSingleLine = true
                if (i == 0) {
                    maxWidth = (resources.displayMetrics.widthPixels * 0.6).toInt()
                    ellipsize = android.text.TextUtils.TruncateAt.START
                }
                setOnClickListener { pick(i) }
                // long press: forget a wrongly learned word (Option + digit on a computer)
                setOnLongClickListener {
                    it.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                    val msg = if (Native.forget(i)) "已忘掉「$word」" else "「$word」不是學來的詞"
                    Toast.makeText(this@ZhuyinImeService, msg, Toast.LENGTH_SHORT).show()
                    refresh()
                    true
                }
            })
        }
        stripScroll.scrollTo(0, 0)
    }

    private fun schemeName(): String {
        val id = Native.currentScheme()
        return Native.schemes().lines().firstOrNull { it.startsWith("$id\t") }?.substringAfter('\t') ?: id
    }

    // ---- physical keyboard (and `adb shell input text`) ----

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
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
}
