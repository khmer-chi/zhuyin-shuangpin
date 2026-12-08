package im.taiwan.zhuyin

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.util.TypedValue
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView

/** Launcher screen: how to enable the keyboard, scheme choice, a test field, licences. */
class SettingsActivity : Activity() {
    private lateinit var status: TextView
    private lateinit var syncStatus: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Native.ensure(this)
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        val pad = (20 * dp).toInt()

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad * 2, pad, pad)
        }
        fun heading(s: String) = col.addView(TextView(this).apply {
            text = s
            setTextColor(p.initial)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            setPadding(0, pad, 0, (6 * dp).toInt())
        })
        fun body(s: String, size: Float = 15f) = col.addView(TextView(this).apply {
            text = s
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
            setLineSpacing(0f, 1.25f)
        })
        fun button(s: String, onClick: () -> Unit) = col.addView(Button(this).apply {
            text = s
            isAllCaps = false
            setOnClickListener { onClick() }
        })

        status = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setPadding(0, (4 * dp).toInt(), 0, 0)
        }
        col.addView(status)

        // test field near the top so it stays above the keyboard
        col.addView(EditText(this).apply {
            hint = "試打：自然碼 vs wf 空白 → 中文"
            minLines = 2
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        })

        button("練習打字") { startActivity(Intent(this, PracticeActivity::class.java)) }
        body("打字時顯示注音，第一個候選字是整句，空白送出。詞庫沒有的詞（例如「優化」），先選「優」再選「化」，下次就會記成一個詞。")

        heading("1. 啟用鍵盤")
        body("設定 → 系統 → 語言與輸入設定 → 螢幕小鍵盤 → 管理鍵盤 → 開啟「注音雙拼」。\n（各家手機的選單名稱略有不同）")
        body("開啟時 Android 會提醒「這個輸入法可能會收集你輸入的所有文字，包括密碼和信用卡號」。這是系統對所有非內建鍵盤的固定警告，按「確定」即可。注音雙拼的選字和學詞都在手機上完成，不會上傳你打的字；在密碼欄位會自動切成英文，不經過選字，也不會記下來。")
        button("開啟鍵盤設定") { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
        heading("2. 切換到注音雙拼")
        body("在任何輸入框長按空白鍵旁的 🌐，或用下面的按鈕選擇鍵盤。")
        button("選擇輸入法") {
            (getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
        }

        heading("鍵位方案")
        val current = Native.currentScheme()
        val group = RadioGroup(this)
        Native.schemes().lines().filter { it.isNotBlank() }.forEach { line ->
            val parts = line.split('\t', limit = 2)
            val id = parts[0]
            val name = parts.getOrElse(1) { id }
            // each button needs its own view id, or the group can't uncheck the others
            val button = RadioButton(this).apply {
                this.id = android.view.View.generateViewId()
                text = name
                setTextColor(p.ink)
                setOnClickListener { Native.setScheme(id) }
            }
            group.addView(button)
            if (id == current) group.check(button.id)
        }
        col.addView(group)

        heading("聲調鍵")
        col.addView(android.widget.CheckBox(this).apply {
            text = "顯示 ˉ ˊ ˇ ˋ ˙ 一排（打完一個字可以補聲調，選字會少很多）"
            setTextColor(p.ink)
            isChecked = Prefs.showTones(this@SettingsActivity)
            setOnCheckedChangeListener { _, on -> Prefs.setShowTones(this@SettingsActivity, on) }
        })

        heading("剪貼簿")
        body("鍵盤上方的 📋 可以貼上最近複製的文字和常用語。複製紀錄只存在這台手機、1 小時後自動刪除，密碼等敏感內容不記。")
        col.addView(android.widget.CheckBox(this).apply {
            text = "記錄複製過的文字"
            setTextColor(p.ink)
            isChecked = Prefs.keepClips(this@SettingsActivity)
            setOnCheckedChangeListener { _, on ->
                Prefs.setKeepClips(this@SettingsActivity, on)
                if (!on) Clips.clearRecent(this@SettingsActivity)
            }
        })

        heading("同步")
        body("在多台裝置間同步學過的詞（端對端加密，可不使用）。")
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
    }

    override fun onResume() {
        super.onResume()
        val imm = getSystemService(INPUT_METHOD_SERVICE) as InputMethodManager
        val enabled = imm.enabledInputMethodList.any { it.packageName == packageName }
        val p = Palette.of(this)
        status.text = if (enabled) "✓ 已啟用" else "尚未啟用 — 請依步驟 1 開啟"
        status.setTextColor(if (enabled) p.final else p.initial)
        showSyncStatus()
        Sync.quietSync(this) { showSyncStatus() }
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
