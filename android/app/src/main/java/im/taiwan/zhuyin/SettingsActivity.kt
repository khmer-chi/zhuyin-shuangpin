package im.taiwan.zhuyin

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.util.TypedValue
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView

/** Launcher screen: three steps to start (enable, switch, try), scheme choice with its key map, tips, settings, licences. */
class SettingsActivity : Activity() {
    private lateinit var step1: TextView
    private lateinit var step2: TextView
    private lateinit var tryField: EditText
    private lateinit var tryHint: TextView
    private lateinit var keyMap: KeyboardView
    private lateinit var keyMapToggle: Button
    private lateinit var syncStatus: TextView
    private lateinit var group: RadioGroup
    private val radioIds = mutableMapOf<String, Int>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Native.ensure(this)
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        val pad = (20 * dp).toInt()

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        fun heading(s: String) = TextView(this).apply {
            text = s
            setTextColor(p.initial)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            setPadding(0, pad, 0, (6 * dp).toInt())
        }.also { col.addView(it) }
        fun body(s: String, size: Float = 15f, color: Int = p.ink) = TextView(this).apply {
            text = s
            setTextColor(color)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
            setLineSpacing(0f, 1.25f)
        }.also { col.addView(it) }
        fun button(s: String, onClick: () -> Unit) = Button(this).apply {
            text = s
            isAllCaps = false
            setOnClickListener { onClick() }
        }.also { col.addView(it) }
        fun check(s: String, on: Boolean, onChange: (Boolean) -> Unit) = col.addView(CheckBox(this).apply {
            text = s
            setTextColor(p.ink)
            isChecked = on
            setOnCheckedChangeListener { _, v -> onChange(v) }
        })

        step1 = heading("")
        body("設定 → 系統 → 語言與輸入設定 → 螢幕小鍵盤 → 管理鍵盤 → 開啟「注音雙拼」。（各家手機的選單名稱略有不同）")
        body("開啟時 Android 會提醒「這個輸入法可能會收集你輸入的所有文字，包括密碼和信用卡號」。這是系統對所有非內建鍵盤的固定警告，按「確定」即可。注音雙拼的選字和學詞都在手機上完成，不會上傳你打的字；在密碼欄位會自動切成英文，不經過選字，也不會記下來。", 14f, p.muted)
        button("開啟鍵盤設定") { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }

        step2 = heading("")
        body("按下面的按鈕，在清單裡選「注音雙拼」。之後打字時，鍵盤上的 🌐 可以切到其他鍵盤。")
        button("選擇輸入法") {
            (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
        }

        heading("步驟 3　試打看看")
        tryHint = body("")
        // the test field right after the steps, so it stays above the keyboard
        tryField = EditText(this).apply {
            minLines = 2
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        col.addView(tryField)
        body("剛開始會比較慢，每天練 3 分鐘，約一兩週就會順手。", 14f, p.muted)
        button("練習打字") { startActivity(Intent(this, PracticeActivity::class.java)) }

        heading("鍵位方案")
        body("每個字固定兩鍵：先按聲母、再按韻母，按鍵上會顯示注音。不確定就用預設的「自然碼雙拼」。", 14f)
        val current = Native.currentScheme()
        group = RadioGroup(this)
        Native.schemes().lines().filter { it.isNotBlank() }.forEach { line ->
            val parts = line.split('\t', limit = 2)
            val id = parts[0]
            val name = parts.getOrElse(1) { id }
            // each button needs its own view id, or the group can't uncheck the others
            val radio = RadioButton(this).apply {
                this.id = View.generateViewId()
                text = name
                setTextColor(p.ink)
                setOnClickListener {
                    Native.setScheme(id)
                    if (id != Prefs.ZHUYIN) Prefs.setLastShuangpin(this@SettingsActivity, id)
                    showScheme()
                }
            }
            radioIds[id] = radio.id
            group.addView(radio)
            if (id == current) group.check(radio.id)
        }
        col.addView(group)
        body("鍵位圖（目前選的方案）", 14f, p.muted)
        keyMap = KeyboardView(this) {}.apply {
            showTones = false
            haptics = false
            // a picture of the keys, not a keyboard (TalkBack skips it; the text below says the same)
            setOnTouchListener { _, _ -> true }
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        col.addView(keyMap, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        keyMapToggle = button("看韻母（第二鍵）") {
            keyMap.awaitingFinal = !keyMap.awaitingFinal
            keyMapToggle.text = if (keyMap.awaitingFinal) "看聲母（第一鍵）" else "看韻母（第二鍵）"
        }
        body("紅字是聲母（第一鍵），藍字是韻母（第二鍵）；一鍵有兩個韻母時上下排。", 13f, p.muted)

        heading("使用技巧")
        body(
            "・一字兩鍵：先聲母、後韻母；按完第一鍵後，接不上的鍵會變淡。\n" +
                "・打一整句再按空白，第一個候選（有框的）就是整句。\n" +
                "・整句裡有字選錯：用候選列兩旁的 ‹ › 換到那個詞，再點正確的字。\n" +
                "・▾ 可以展開全部候選字。\n" +
                "・學錯的詞：長按候選字 →「忘記」。候選字右上有小點的是你學過的詞。\n" +
                "・⇤ 清前／清後 ⇥ 要「長按」才會清除游標前／後的文字；清除後 10 秒內可以按「復原」。\n" +
                "・📋 可以貼上最近複製的文字和常用語。\n" +
                "・最下排 🌐 旁的「注」切到一般注音（大千）鍵盤，再按「雙」切回原本的雙拼方案。",
            14f,
        )

        heading("聲調鍵")
        check("顯示 ˉ ˊ ˇ ˋ ˙ 一排（打完一個字可以補聲調，選字會少很多）", Prefs.showTones(this)) { Prefs.setShowTones(this, it) }

        heading("成對括號")
        check("打「會自動補上」，游標停在中間；再按一次」就跳出去", Prefs.pairs(this)) { Prefs.setPairs(this, it) }
        body("符號鍵盤上的「」是一個鍵：點一下打一組，在」前面再點一下就跳出去；長按可以只打一邊。", 13f, p.muted)

        heading("按鍵回饋")
        check("按鍵震動", Prefs.haptics(this)) { Prefs.setHaptics(this, it) }
        check("按鍵音", Prefs.sound(this)) { Prefs.setSound(this, it) }

        heading("學過的詞")
        body("看看鍵盤記住了哪些詞，刪掉學錯的，或全部重設。", 14f)
        button("學過的詞") { startActivity(Intent(this, LearnedWordsActivity::class.java)) }

        heading("剪貼簿")
        body("鍵盤上方的 📋 可以貼上最近複製的文字和常用語。複製紀錄只存在這台手機、1 小時後自動刪除，密碼等敏感內容不記。", 14f)
        check("記錄複製過的文字", Prefs.keepClips(this)) { on ->
            Prefs.setKeepClips(this, on)
            if (!on) Clips.clearRecent(this)
        }

        heading("同步")
        body("在多台裝置間同步學過的詞（端對端加密，可不使用）。", 14f)
        syncStatus = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setTextColor(p.muted)
        }
        col.addView(syncStatus)
        button("同步設定") { startActivity(Intent(this, SyncActivity::class.java)) }

        heading("授權")
        body(
            "詞頻：國家教育研究院《通用詞頻表》CC BY\n" +
                "詞庫：McBopomofo（小麥注音）MIT\n" +
                "詞庫：libchewing 資料 CC BY 4.0\n" +
                "雙拼方案規則參考 RIME rime-double-pinyin\n" +
                "注音雙拼 © taiwan.im",
            13f,
        )

        setContentView(ScrollView(this).apply {
            setBackgroundColor(p.bg)
            addView(col)
            // Android 15 draws edge-to-edge and ignores adjustResize: pad for bars and keyboard ourselves
            setOnApplyWindowInsetsListener { v, insets ->
                if (android.os.Build.VERSION.SDK_INT >= 30) {
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
                    v.setPadding(0, bars.top, 0, bars.bottom)
                }
                insets
            }
        })
        showScheme()
    }

    override fun onResume() {
        super.onResume()
        // the keyboard's 注/雙 key may have changed the scheme
        Native.reloadSettings()
        radioIds[Native.currentScheme()]?.let { if (group.checkedRadioButtonId != it) group.check(it) }
        showScheme()
        showSteps()
        showSyncStatus()
        Sync.quietSync(this) { showSyncStatus() }
    }

    /** The input method picker is a dialog: no onResume when it closes. */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) showSteps()
    }

    private fun showSteps() {
        val p = Palette.of(this)
        val imm = getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager
        val enabled = imm.enabledInputMethodList.any { it.packageName == packageName }
        val current = Settings.Secure.getString(contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)
            ?.startsWith("$packageName/") == true
        step1.text = if (enabled) "✓ 步驟 1　啟用鍵盤（已完成）" else "步驟 1　啟用鍵盤"
        step1.setTextColor(if (enabled) p.final else p.initial)
        step2.text = if (current) "✓ 步驟 2　切換成注音雙拼（已完成）" else "步驟 2　切換成注音雙拼"
        step2.setTextColor(if (current) p.final else p.initial)
    }

    /** The try-it hint and the key map follow the chosen scheme. */
    private fun showScheme() {
        val id = Native.currentScheme()
        keyMap.setLabels(Native.keyLabels(id))
        val keys = Native.drillStart("中文", "ㄓㄨㄥ ㄨㄣˊ")?.lines()?.joinToString("") { it.substringAfterLast('\t') }
        val text = if (keys.isNullOrEmpty()) "點下面的框，用注音雙拼打字。"
        else "點下面的框，打 " + keys.map { if (it == ' ') "空白" else it.uppercaseChar().toString() }.joinToString(" ") +
            "，再按空白 → 中文"
        tryHint.text = text
        tryField.hint = text.substringAfter("打 ").let { "試打：$it" }
    }

    private fun showSyncStatus() {
        val last = Sync.lastSync(this)
        syncStatus.text = when {
            !Sync.signedIn(this) -> "未登入"
            !Sync.ready(this) -> "已登入，還沒設定復原碼"
            last == 0L -> "已登入，還沒同步過"
            else -> "上次同步：" + java.text.SimpleDateFormat("yyyy/M/d HH:mm", java.util.Locale.TAIWAN).format(java.util.Date(last))
        }
    }
}
