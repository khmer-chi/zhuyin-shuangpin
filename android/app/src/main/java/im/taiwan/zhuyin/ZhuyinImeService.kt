package im.taiwan.zhuyin

import android.inputmethodservice.InputMethodService
import android.os.Build
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.WindowInsets
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView

/**
 * The keyboard. Keys go to the Rust core; the preedit is shown as composing text in
 * the editor and the candidates in a strip above the keys. Physical keyboards work too.
 */
class ZhuyinImeService : InputMethodService() {
    private lateinit var keyboard: KeyboardView
    private lateinit var strip: LinearLayout
    private lateinit var stripScroll: HorizontalScrollView
    private var candidates: List<String> = emptyList()
    private var english = false
    /** key-up events to swallow because we handled their key-down */
    private val consumed = mutableSetOf<Int>()

    override fun onCreate() {
        super.onCreate()
        Native.ensure(this)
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
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (46 * dp).toInt())
        }
        keyboard = KeyboardView(this, ::onKey)
        keyboard.setLabels(Native.keyLabels(Native.currentScheme()))
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(p.bg)
            addView(stripScroll)
            addView(keyboard)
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
        keyboard.setLabels(Native.keyLabels(Native.currentScheme()))
        Native.cancel()
        val cls = info.inputType and InputType.TYPE_MASK_CLASS
        val variation = info.inputType and InputType.TYPE_MASK_VARIATION
        val latinOnly = cls == InputType.TYPE_CLASS_TEXT && variation in setOf(
            InputType.TYPE_TEXT_VARIATION_PASSWORD, InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD, InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_URI,
        )
        english = latinOnly
        keyboard.english = english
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
        when (k.kind) {
            Kind.CHAR -> typeChar(k.value[0])
            Kind.TEXT -> { commitComposition(); commit(k.value) }
            Kind.DEL -> delete()
            Kind.SPACE -> if (Native.isComposing()) commitComposition() else commit(" ")
            Kind.ENTER -> if (Native.isComposing()) commitComposition() else enter()
            Kind.MODE -> {
                commitComposition()
                english = !english
                keyboard.english = english
            }
            Kind.SYMBOLS -> keyboard.symbols = true
            Kind.LETTERS -> keyboard.symbols = false
            Kind.GLOBE -> switchKeyboard()
        }
    }

    private fun typeChar(c: Char) {
        if (english) {
            commit(c.toString())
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
        if (pre.isEmpty()) {
            ic?.setComposingText("", 1)
            ic?.finishComposingText()
        } else {
            ic?.setComposingText(pre, 1)
        }
        candidates = if (pre.isEmpty()) emptyList() else Native.candidates(60).split('\n').filter { it.isNotEmpty() }
        if (::strip.isInitialized) renderStrip()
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
                setOnClickListener { pick(i) }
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
            (keyCode == KeyEvent.KEYCODE_SPACE || keyCode == KeyEvent.KEYCODE_ENTER) && composing -> {
                commitComposition(); true
            }
            keyCode == KeyEvent.KEYCODE_ESCAPE && composing -> { Native.cancel(); refresh(); true }
            composing && ch in '1'..'9' && !event.isShiftPressed && candidates.isNotEmpty() -> {
                val i = ch - '1'
                if (i < candidates.size) pick(i)
                true
            }
            composing && event.isShiftPressed && ch in "!@#$%" -> {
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
