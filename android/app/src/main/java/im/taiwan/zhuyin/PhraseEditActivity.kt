package im.taiwan.zhuyin

import android.app.Activity
import android.os.Bundle
import android.util.TypedValue
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/** Add or edit one 常用語 (opened from the keyboard's 📋 panel, which has no text field of its own). */
class PhraseEditActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val p = Palette.of(this)
        val dp = resources.displayMetrics.density
        val pad = (20 * dp).toInt()
        val index = intent.getIntExtra(EXTRA_INDEX, -1)
        val old = Clips.phrases(this).getOrNull(index)
        title = if (old == null) "新增常用語" else "編輯常用語"

        val field = EditText(this).apply {
            setText(old ?: "")
            hint = "例如：我在路上了，大概 10 分鐘到"
            minLines = 3
            setSelection(text.length)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        fun button(label: String, onClick: () -> Unit) = Button(this).apply {
            text = label
            isAllCaps = false
            setOnClickListener { onClick() }
        }
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            setBackgroundColor(p.bg)
            addView(TextView(this@PhraseEditActivity).apply {
                text = title
                setTextColor(p.initial)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
                setPadding(0, 0, 0, (8 * dp).toInt())
            })
            addView(field)
            addView(LinearLayout(this@PhraseEditActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                addView(button("儲存") {
                    val text = field.text.toString().trim()
                    when {
                        text.isEmpty() -> Toast.makeText(this@PhraseEditActivity, "還沒有輸入文字", Toast.LENGTH_SHORT).show()
                        !Clips.setPhrase(this@PhraseEditActivity, index, text) ->
                            Toast.makeText(this@PhraseEditActivity, "常用語裡已經有了", Toast.LENGTH_SHORT).show()
                        else -> { Toast.makeText(this@PhraseEditActivity, "已儲存", Toast.LENGTH_SHORT).show(); finish() }
                    }
                })
                addView(button("取消") { finish() })
                if (old != null) addView(button("刪除") { Clips.removePhrase(this@PhraseEditActivity, old); finish() })
            })
            setOnApplyWindowInsetsListener { v, insets ->
                if (android.os.Build.VERSION.SDK_INT >= 30) {
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
                    v.setPadding(pad, pad + bars.top, pad, pad + bars.bottom)
                }
                insets
            }
        }
        setContentView(col)
        field.requestFocus()
    }

    companion object {
        /** the phrase to edit, or -1 for a new one */
        const val EXTRA_INDEX = "index"
    }
}
