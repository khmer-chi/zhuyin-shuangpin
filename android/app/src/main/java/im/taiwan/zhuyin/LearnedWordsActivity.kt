package im.taiwan.zhuyin

import android.app.Activity
import android.app.AlertDialog
import android.os.Bundle
import android.text.Editable
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast

/** 學過的詞: what the keyboard learned from the user's picks; search, remove one, or reset all. */
class LearnedWordsActivity : Activity() {
    /** word, zhuyin, times picked */
    private data class Word(val word: String, val zhuyin: String, val count: Int)

    private lateinit var p: Palette
    private lateinit var list: LinearLayout
    private lateinit var summary: TextView
    private lateinit var search: EditText
    private var words: List<Word> = emptyList()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Native.ensure(this)
        p = Palette.of(this)
        val dp = resources.displayMetrics.density
        val pad = (20 * dp).toInt()
        title = "學過的詞"

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        col.addView(TextView(this).apply {
            text = "學過的詞"
            setTextColor(p.initial)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
        })
        col.addView(TextView(this).apply {
            text = "你選過的字詞，鍵盤會記住、下次排前面。學錯的可以刪掉；打字時長按候選字也能忘記。"
            setTextColor(p.ink)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setLineSpacing(0f, 1.2f)
            setPadding(0, (6 * dp).toInt(), 0, (6 * dp).toInt())
        })
        search = EditText(this).apply {
            hint = "搜尋（字或注音）"
            isSingleLine = true
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) = render()
            })
        }
        col.addView(search, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        summary = TextView(this).apply {
            setTextColor(p.muted)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(0, (4 * dp).toInt(), 0, (4 * dp).toInt())
        }
        col.addView(summary)
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        col.addView(list)
        col.addView(Button(this).apply {
            text = "全部重設"
            isAllCaps = false
            setOnClickListener { confirmReset() }
        })

        setContentView(ScrollView(this).apply {
            setBackgroundColor(p.bg)
            addView(col)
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
        load()
    }

    private fun load() {
        words = Native.userWords(100_000).lines().filter { it.isNotBlank() }.mapNotNull {
            val c = it.split('\t')
            if (c.size < 3) null else Word(c[0], c[1], c[2].toIntOrNull() ?: 0)
        }
        render()
    }

    private fun render() {
        val dp = resources.displayMetrics.density
        val q = search.text.toString().trim()
        val shown = if (q.isEmpty()) words else words.filter { q in it.word || q in it.zhuyin.replace(" ", "") || q in it.zhuyin }
        val limit = 300
        summary.text = when {
            words.isEmpty() -> "還沒有學過的詞。"
            q.isEmpty() -> "共 ${words.size} 個" + if (shown.size > limit) "，先列出最常用的 $limit 個，可以用搜尋找其他的" else ""
            else -> "找到 ${shown.size} 個" + if (shown.size > limit) "（只列出前 $limit 個）" else ""
        }
        list.removeAllViews()
        shown.take(limit).forEach { w ->
            list.addView(LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, (6 * dp).toInt(), 0, (6 * dp).toInt())
                addView(LinearLayout(this@LearnedWordsActivity).apply {
                    orientation = LinearLayout.VERTICAL
                    addView(TextView(this@LearnedWordsActivity).apply {
                        text = w.word
                        setTextColor(p.ink)
                        setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
                    })
                    addView(TextView(this@LearnedWordsActivity).apply {
                        text = "${w.zhuyin}・選過 ${w.count} 次"
                        setTextColor(p.muted)
                        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                    })
                }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                addView(TextView(this@LearnedWordsActivity).apply {
                    text = "刪除"
                    gravity = Gravity.CENTER
                    setTextColor(p.initial)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
                    contentDescription = "刪除「${w.word}」"
                    setPadding((16 * dp).toInt(), 0, (16 * dp).toInt(), 0)
                    minHeight = (44 * dp).toInt()
                    setOnClickListener {
                        if (Native.userForget(w.word, w.zhuyin)) {
                            Toast.makeText(this@LearnedWordsActivity, "已刪除「${w.word}」", Toast.LENGTH_SHORT).show()
                        }
                        load()
                    }
                })
            })
        }
    }

    private fun confirmReset() {
        if (words.isEmpty()) return
        AlertDialog.Builder(this)
            .setTitle("全部重設？")
            .setMessage("會刪掉全部 ${words.size} 個學過的詞，選字順序回到剛安裝時。這個動作不能復原。")
            .setPositiveButton("全部刪除") { _, _ ->
                val n = Native.userReset()
                Toast.makeText(this, "已刪除 $n 個詞", Toast.LENGTH_SHORT).show()
                load()
            }
            .setNegativeButton("取消", null)
            .show()
    }
}
