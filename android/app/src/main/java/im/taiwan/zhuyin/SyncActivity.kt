package im.taiwan.zhuyin

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.graphics.Typeface
import android.os.Bundle
import android.os.CancellationSignal
import android.os.PersistableBundle
import android.text.InputType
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
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.CustomCredential
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.NoCredentialException
import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * 同步: sign in with Google, set up the recovery code (make one on the first device,
 * type it on the others), sync now, sign out, delete the account.
 */
class SyncActivity : Activity() {
    private lateinit var p: Palette
    private lateinit var col: LinearLayout
    private var dp = 1f

    private var busy = false
    private var status = ""
    private var statusIsError = false
    /** a code made for the first device, shown until the user confirms they kept it */
    private var newCode: String? = null
    /** whether the account already has synced data (null: not checked yet) */
    private var remoteHasData: Boolean? = null
    /** the user chose to type an existing code instead of making one */
    private var typeCode = false
    private var showCode = false
    /** the account's sync plan from the server (null: not asked yet) */
    private var plan: Sync.Plan? = null
    private var planAsked = false
    private lateinit var billing: Billing

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Native.ensure(this)
        p = Palette.of(this)
        dp = resources.displayMetrics.density
        billing = Billing(this, changed = { if (!isDestroyed) render() }) { r -> purchaseReported(r) }
        if (Sync.signedIn(this)) billing.restore(quiet = true) // report purchases the server hasn't confirmed
        savedInstanceState?.let {
            newCode = it.getString("new_code")
            typeCode = it.getBoolean("type_code")
            if (it.containsKey("has_data")) remoteHasData = it.getBoolean("has_data")
        }
        val pad = (20 * dp).toInt()
        col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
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
        render()
    }

    override fun onDestroy() {
        billing.end()
        super.onDestroy()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        newCode?.let { outState.putString("new_code", it) }
        outState.putBoolean("type_code", typeCode)
        remoteHasData?.let { outState.putBoolean("has_data", it) }
    }

    // ---- building blocks (same look as the settings screen) ----

    private fun heading(s: String) = col.addView(TextView(this).apply {
        text = s
        setTextColor(p.initial)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
        setPadding(0, (20 * dp).toInt(), 0, (6 * dp).toInt())
    })

    private fun body(s: String, size: Float = 15f, color: Int = p.ink) = col.addView(TextView(this).apply {
        text = s
        setTextColor(color)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        setLineSpacing(0f, 1.25f)
    })

    private fun button(s: String, onClick: () -> Unit) = col.addView(Button(this).apply {
        text = s
        isAllCaps = false
        isEnabled = !busy
        setOnClickListener { onClick() }
    })

    /** The code in two lines of four groups, large and monospaced. */
    private fun codeBox(code: String) = col.addView(TextView(this).apply {
        val groups = code.split('-')
        text = groups.take(4).joinToString("  ") + "\n" + groups.drop(4).joinToString("  ")
        typeface = Typeface.MONOSPACE
        setTextIsSelectable(true)
        setTextColor(p.ink)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 19f)
        letterSpacing = 0.05f
        gravity = Gravity.CENTER
        setLineSpacing(0f, 1.4f)
        val v = (14 * dp).toInt()
        setPadding(v / 2, v, v / 2, v)
        background = android.graphics.drawable.GradientDrawable().apply {
            setColor(p.key)
            cornerRadius = 10 * dp
            setStroke(dp.toInt().coerceAtLeast(1), p.shadow)
        }
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            .apply { topMargin = (8 * dp).toInt(); bottomMargin = (4 * dp).toInt() }
    })

    private fun statusLine() {
        if (busy) body("處理中…", 14f, p.muted)
        else if (status.isNotEmpty()) body(status, 14f, if (statusIsError) p.initial else p.final)
    }

    private fun copy(code: String) {
        val clip = ClipData.newPlainText("復原碼", code)
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        }
        (getSystemService(CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip)
        if (android.os.Build.VERSION.SDK_INT < 33) Toast.makeText(this, "已複製復原碼", Toast.LENGTH_SHORT).show()
    }

    // ---- screens ----

    private fun render() {
        col.removeAllViews()
        heading("同步學過的詞")
        body(
            "在手機、電腦之間同步你選過的詞。詞庫在這台裝置上加密後才上傳，" +
                "金鑰來自只有你知道的復原碼，伺服器看不到內容。不登入也能照常使用。",
        )
        val token = Sync.token(this)
        val code = Sync.code(this)
        if (token != null && !planAsked) checkPlan(token)
        when {
            token == null -> signedOut(code != null)
            plan?.needed == true -> paywall()
            code == null -> setUpCode(token)
            else -> signedInReady(code)
        }
    }

    // ---- 同步方案 (subscription) ----

    /** Ask the server for the plan, quietly (no busy state; a failure just leaves it unknown). */
    private fun checkPlan(token: String) {
        planAsked = true
        Thread {
            val r = Sync.Result(Native.syncMe(Sync.BASE, token))
            runOnUiThread {
                if (r.kind == "not_logged_in") Sync.sessionExpired(this)
                Sync.Plan.of(r)?.let { plan = it }
                if (!isDestroyed) render()
            }
        }.start()
    }

    /** The server said syncing needs a plan (402). */
    private fun paymentRequired() {
        plan = (plan ?: Sync.Plan(false, 0L, "", "", true)).copy(subscribed = false, required = true)
        planAsked = false // ask again for the details
    }

    private fun purchaseReported(r: Sync.Result) {
        if (isDestroyed) return
        val newPlan = Sync.Plan.of(r)
        if (newPlan != null) {
            val was = plan?.subscribed == true
            plan = newPlan
            if (newPlan.subscribed && !was) {
                status = "已開通同步方案"
                statusIsError = false
                if (Sync.code(this) != null) return syncNow()
            }
        } else {
            if (r.kind == "not_logged_in") Sync.sessionExpired(this)
            status = if (r.kind == "server") "伺服器暫時無法確認這筆購買，請稍後按「恢復購買」。" else r.message
            statusIsError = true
        }
        render()
    }

    private fun planName(id: String) = if (id == Billing.PRODUCT_IDS[1]) "月繳" else "年繳"

    private fun openUrl(url: String) = try {
        startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)))
    } catch (e: android.content.ActivityNotFoundException) {
        Toast.makeText(this, url, Toast.LENGTH_LONG).show()
    }

    private fun manageSubscription() = openUrl(
        "https://play.google.com/store/account/subscriptions?package=$packageName" +
            (plan?.productId?.takeIf { it.isNotEmpty() }?.let { "&sku=$it" } ?: ""),
    )

    private fun paywall() {
        Sync.account(this)?.let { body("已登入：$it", 14f, p.muted) }
        heading("同步方案")
        body("打字永遠免費；在多台裝置間同步學過的詞需要訂閱。")
        if (billing.plans.isEmpty() && !billing.loading && billing.error == null) billing.loadPlans()
        when {
            billing.loading -> body("正在取得方案…", 14f, p.muted)
            billing.error != null -> {
                body(billing.error!!, 14f, p.initial)
                button("重試") { billing.loadPlans() }
            }
        }
        for (plan in billing.plans) {
            button(
                "${planName(plan.id)}　${plan.price}／${plan.per}" +
                    (if (plan.yearly) "（推薦）" else "") +
                    (plan.trial?.let { "\n$it" } ?: ""),
            ) { billing.buy(plan) }
        }
        statusLine()
        button("恢復購買") {
            status = ""
            billing.restore()
        }
        body(
            "訂閱會自動續訂，可隨時在 Google Play「付款和訂閱」取消，取消後可用到這期結束。" +
                "有免費試用的話，試用結束前沒有取消就會開始收費。付款由 Google Play 處理。",
            13f,
            p.muted,
        )
        button("隱私權政策") { openUrl("https://zhuyin.taiwan.im/privacy") }
        heading("帳號")
        button("登出") { signOut() }
        button("刪除帳號") { confirmDelete() }
    }

    private fun signedOut(hadCode: Boolean) {
        if (hadCode) body("登入已過期，請重新登入。", 14f, p.muted)
        button("用 Google 帳號登入") { signInWithGoogle() }
        statusLine()
        body("登入只用來分辨是哪個帳號的資料。上傳的只有加密後的詞庫，不包含你打的其他文字。", 13f, p.muted)
    }

    private fun setUpCode(token: String) {
        Sync.account(this)?.let { body("已登入：$it", 14f, p.muted) }
        val hasData = remoteHasData
        when {
            hasData == null -> {
                statusLine()
                if (busy) Unit
                else if (statusIsError) button("重試") { status = ""; statusIsError = false; render() }
                else checkRemote(token)
            }
            hasData || typeCode -> enterCode(hasData)
            else -> firstDevice()
        }
        heading("登出")
        button("登出") { signOut() }
    }

    /** First device: make the code and show it. */
    private fun firstDevice() {
        val code = newCode ?: Native.syncNewCode().also { newCode = it }
        heading("你的復原碼")
        body("其他裝置要輸入這組復原碼，才能讀取同步的詞。請抄下來或存在密碼管理工具裡。")
        codeBox(code)
        button("複製復原碼") { copy(code) }
        body(
            "⚠ 弄丟復原碼，雲端上的資料就無法復原（我們也沒辦法幫你找回）。" +
                "這台裝置上的詞不受影響。",
            14f,
            p.initial,
        )
        button("我已記下，開始同步") {
            Sync.setCode(this, code)
            newCode = null
            syncNow()
        }
        statusLine()
        body("已經在別的裝置設定過？", 13f, p.muted)
        button("改為輸入現有的復原碼") { typeCode = true; render() }
    }

    /** Another device already synced: type its code. */
    private fun enterCode(hasData: Boolean) {
        heading("輸入復原碼")
        body(
            if (hasData) "這個帳號已經在別的裝置同步過。請輸入當時產生的復原碼（在那台裝置的「同步」頁可以看到）。"
            else "請輸入另一台裝置上的復原碼。",
        )
        val field = EditText(this).apply {
            hint = "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
            typeface = Typeface.MONOSPACE
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        col.addView(field)
        button("確定") {
            val code = Native.syncNormalizeCode(field.text.toString())
            if (code == null) {
                status = "復原碼不正確，請再檢查一次（32 個英數字）"
                statusIsError = true
                render()
            } else {
                Sync.setCode(this, code)
                syncNow()
            }
        }
        statusLine()
        if (!hasData) {
            button("返回，產生新的復原碼") { typeCode = false; render() }
        } else {
            body("忘了復原碼？刪除帳號後重新開始，會產生新的復原碼。雲端上的舊資料會刪除，各裝置上的詞不受影響。", 13f, p.muted)
            button("刪除帳號") { confirmDelete() }
        }
    }

    private fun signedInReady(code: String) {
        Sync.account(this)?.let { body("已登入：$it", 14f, p.muted) }
        val last = Sync.lastSync(this)
        body(
            if (last == 0L) "還沒同步過"
            else "上次同步：" + SimpleDateFormat("yyyy/M/d HH:mm", Locale.TAIWAN).format(Date(last)),
            14f,
            p.muted,
        )
        button("立即同步") { syncNow() }
        statusLine()
        if (statusIsError && status.isNotEmpty() && lastErrorKind == "wrong_key") {
            body("這組復原碼和雲端上的資料對不上，可能是打錯了，或帳號已改用新的復原碼。", 13f, p.muted)
            button("重新輸入復原碼") {
                Sync.setCode(this, null)
                remoteHasData = true
                status = ""
                render()
            }
        }

        heading("復原碼")
        body("在其他裝置登入同一個帳號，再輸入這組復原碼。", 14f)
        if (showCode) {
            codeBox(code)
            button("複製復原碼") { copy(code) }
            button("隱藏") { showCode = false; render() }
        } else {
            button("顯示復原碼") { showCode = true; render() }
        }

        plan?.let { pl ->
            heading("同步方案")
            when {
                pl.subscribed -> {
                    val until = if (pl.expires > 0) "，這期到 " + SimpleDateFormat("yyyy/M/d", Locale.TAIWAN).format(Date(pl.expires)) else ""
                    body("${planName(pl.productId)}$until", 14f)
                    if (pl.platform == "google") button("管理訂閱") { manageSubscription() }
                    else if (pl.platform == "apple") body("這個訂閱是在 App Store 購買的，請在 iPhone 或 iPad 上管理。", 13f, p.muted)
                }
                else -> body("測試期間免費。", 14f, p.muted)
            }
        }

        heading("帳號")
        button("登出") { signOut() }
        button("刪除帳號") { confirmDelete() }
    }

    // ---- actions ----

    private var lastErrorKind = ""

    /** Run `work` off the main thread, then `done` on it (if the screen is still open). */
    private fun background(work: () -> Sync.Result, done: (Sync.Result) -> Unit) {
        busy = true
        status = ""
        render()
        Thread {
            val r = work()
            runOnUiThread {
                busy = false
                lastErrorKind = if (r.ok) "" else r.kind
                if (r.kind == "not_logged_in") Sync.sessionExpired(this)
                if (r.kind == "payment_required") {
                    paymentRequired()
                    if (!isDestroyed) render() // the plans, instead of an error
                    return@runOnUiThread
                }
                if (!isDestroyed) done(r)
            }
        }.start()
    }

    private fun show(r: Sync.Result, okText: String) {
        status = if (r.ok) okText else r.message
        statusIsError = !r.ok
        render()
    }

    private fun checkRemote(token: String) = background({ Sync.Result(Native.syncHasData(Sync.BASE, token)) }) { r ->
        if (r.ok) remoteHasData = r.values.firstOrNull() == "1"
        show(r, "")
    }

    private fun syncNow() = background({ Sync.syncNow(this) }) { r ->
        if (r.kind == "wrong_key" && Sync.lastSync(this) == 0L) {
            // a code typed just now that doesn't fit: ask again
            Sync.setCode(this, null)
            remoteHasData = true
            status = "這組復原碼和雲端上的資料對不上，請再檢查一次"
            statusIsError = true
            render()
        } else {
            show(r, Sync.describe(r))
        }
    }

    private fun signInWithGoogle() {
        val option = GetSignInWithGoogleOption.Builder(Sync.GOOGLE_SERVER_CLIENT_ID).build()
        val request = GetCredentialRequest.Builder().addCredentialOption(option).build()
        busy = true
        status = ""
        render()
        CredentialManager.create(this).getCredentialAsync(
            this,
            request,
            CancellationSignal(),
            mainExecutor,
            object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                override fun onResult(result: GetCredentialResponse) {
                    val c = result.credential
                    if (c is CustomCredential && c.type == GoogleIdTokenCredential.TYPE_GOOGLE_ID_TOKEN_CREDENTIAL) {
                        val google = try {
                            GoogleIdTokenCredential.createFrom(c.data)
                        } catch (e: Exception) {
                            null
                        }
                        if (google != null) {
                            exchange(google.idToken, google.id)
                            return
                        }
                    }
                    busy = false
                    show(Sync.Result("error\tGoogle 沒有傳回登入資料，請再試一次"), "")
                }

                override fun onError(e: GetCredentialException) {
                    busy = false
                    when (e) {
                        is GetCredentialCancellationException -> { status = ""; render() }
                        is NoCredentialException -> show(Sync.Result("error\t這台裝置上沒有可用的 Google 帳號"), "")
                        else -> show(Sync.Result("error\tGoogle 登入失敗：${e.message ?: e.type}"), "")
                    }
                }
            },
        )
    }

    /** Trade the Google ID token for our session token. */
    private fun exchange(idToken: String, account: String) =
        background({ Sync.Result(Native.syncLogin(Sync.BASE, "google", idToken)) }) { r ->
            if (r.ok) {
                Sync.signIn(this, r.values[0], account)
                remoteHasData = null
                typeCode = false
                plan = null
                planAsked = false
                billing.restore(quiet = true) // a purchase made while signed out
            }
            show(r, "已登入")
        }

    private fun signOut() {
        val code = Sync.code(this)
        AlertDialog.Builder(this)
            .setTitle("登出同步？")
            .setMessage(
                "這台裝置上學過的詞會留著，只是不再同步。" +
                    (if (code != null) "\n\n之後再登入需要輸入復原碼：\n$code" else ""),
            )
            .setPositiveButton("登出") { _, _ ->
                val token = Sync.token(this)
                background({
                    // best effort: the server forgets the session; this device forgets it regardless
                    if (token != null) Native.syncLogout(Sync.BASE, token)
                    Sync.Result("ok")
                }) {
                    Sync.clear(this)
                    remoteHasData = null
                    newCode = null
                    showCode = false
                    plan = null
                    planAsked = false
                    show(it, "已登出")
                }
            }
            .setNegativeButton("取消", null)
            .show()
    }

    private fun confirmDelete() {
        AlertDialog.Builder(this)
            .setTitle("刪除同步帳號？")
            .setMessage(
                "雲端上加密的詞庫和帳號會永久刪除，無法復原。\n\n各裝置上已經學過的詞不受影響。" +
                    (if (plan?.subscribed == true) "\n\n訂閱不會因此取消，請到 Google Play（或 App Store）取消。" else ""),
            )
            .setPositiveButton("刪除") { _, _ ->
                val token = Sync.token(this) ?: return@setPositiveButton
                background({ Sync.Result(Native.syncDeleteAccount(Sync.BASE, token)) }) { r ->
                    if (r.ok) {
                        Sync.clear(this)
                        remoteHasData = null
                        newCode = null
                        showCode = false
                        plan = null
                        planAsked = false
                    }
                    show(r, "帳號已刪除")
                }
            }
            .setNegativeButton("取消", null)
            .show()
    }
}
