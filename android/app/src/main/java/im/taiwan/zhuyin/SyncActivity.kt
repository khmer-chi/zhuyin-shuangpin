package im.taiwan.zhuyin

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.graphics.Typeface
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.GradientDrawable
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
import android.widget.ImageView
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
import com.google.mlkit.common.MlKitException
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * 同步: sign in with Google, set up the recovery code (made quietly on the first device,
 * moved to the others by QR code, or typed), sync now, add a new device, sign out, delete
 * the account.
 */
class SyncActivity : Activity() {
    private lateinit var p: Palette
    private lateinit var col: LinearLayout
    private var dp = 1f

    private var busy = false
    private var status = ""
    private var statusIsError = false
    /** whether the account already has synced data (null: not checked yet) */
    private var remoteHasData: Boolean? = null
    /** a new device: the user chose to type the code instead of using a QR code */
    private var typeCode = false
    /** a step queued from render() to run once the screen is drawn */
    private var queued = false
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

    override fun onResume() {
        super.onResume()
        resumed = true
        if (onJoinScreen) startPairing()
    }

    override fun onPause() {
        resumed = false
        stopPairing() // the scanner is another activity: this pauses while it is open
        super.onPause()
    }

    override fun onDestroy() {
        stopPairing()
        billing.end()
        super.onDestroy()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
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

    /** The main action of a screen: taller, larger text. */
    private fun bigButton(s: String, onClick: () -> Unit) = col.addView(Button(this).apply {
        text = s
        isAllCaps = false
        isEnabled = !busy
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
        minHeight = (64 * dp).toInt()
        setOnClickListener { onClick() }
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            .apply { topMargin = (8 * dp).toInt(); bottomMargin = (4 * dp).toInt() }
    })

    /** Black on white with a 4-module quiet zone, scaled by whole pixels so it stays crisp. */
    private fun qrBitmap(text: String): Bitmap? {
        val parts = Native.qrModules(text)?.split('\t') ?: return null
        val w = parts[0].toIntOrNull() ?: return null
        val m = parts.getOrNull(1) ?: return null
        if (w <= 0 || m.length != w * w) return null
        val quiet = 4
        val n = w + 2 * quiet
        val scale = ((240 * dp) / n).toInt().coerceAtLeast(2)
        val size = n * scale
        val px = IntArray(size * size) { -1 } // white
        for (y in 0 until w) for (x in 0 until w) {
            if (m[y * w + x] != '1') continue
            for (dy in 0 until scale) {
                val row = ((y + quiet) * scale + dy) * size + (x + quiet) * scale
                px.fill(0xFF000000.toInt(), row, row + scale)
            }
        }
        return Bitmap.createBitmap(px, size, size, Bitmap.Config.ARGB_8888)
    }

    private fun qrImage(bmp: Bitmap) = col.addView(ImageView(this).apply {
        setImageDrawable(BitmapDrawable(resources, bmp).apply { isFilterBitmap = false })
        contentDescription = "配對用的 QR code"
        layoutParams = LinearLayout.LayoutParams(bmp.width, bmp.height).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            topMargin = (10 * dp).toInt()
            bottomMargin = (6 * dp).toInt()
        }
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
        background = GradientDrawable().apply {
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
        onJoinScreen = false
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
        if (!onJoinScreen) stopPairing() else if (resumed) startPairing()
    }

    /** Run `step` after this render (it may render again itself), one at a time. */
    private fun later(step: () -> Unit) {
        if (queued) return
        queued = true
        col.post {
            queued = false
            if (!isDestroyed) step()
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
                else later { checkRemote(token) }
            }
            hasData && typeCode -> enterCode()
            hasData -> joinFromOtherDevice()
            else -> {
                body("正在設定…", 14f, p.muted)
                later { firstDevice() }
            }
        }
        heading("登出")
        button("登出") { signOut() }
    }

    /** First device: make the code quietly and sync right away; it can be looked up later. */
    private fun firstDevice() {
        if (Sync.token(this) == null || remoteHasData != false) return render()
        if (Sync.code(this) == null) Sync.setCode(this, Native.syncNewCode())
        syncNow()
    }

    /** A new device of an account that already syncs: get the code from another device by QR code. */
    private fun joinFromOtherDevice() {
        onJoinScreen = true
        heading("從其他裝置加入")
        body("這個帳號已經在其他裝置同步過。讓那台裝置把復原碼傳過來就好，不用自己輸入。")
        bigButton("掃描 QR code") { scanQr() }
        body("掃描電腦或其他裝置「同步」頁上的 QR code。", 13f, p.muted)
        statusLine()

        heading("或用另一台已同步的手機掃這個 QR code")
        val bmp = pairQr
        if (bmp != null) qrImage(bmp) else body("正在產生 QR code…", 14f, p.muted)
        body("在那台手機的「同步」頁按「加入新裝置」。收到後這裡會自動完成設定。", 13f, p.muted)
        if (pairNote.isNotEmpty()) body(pairNote, 13f, p.initial)

        button("改為手動輸入復原碼") { typeCode = true; status = ""; render() }
    }

    /** Type the code by hand (it is on the other device's 同步 page). */
    private fun enterCode() {
        heading("輸入復原碼")
        body("請輸入其他裝置上的復原碼（在那台裝置的「同步」頁按「查看復原碼」）。")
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
        button("改用 QR code") { typeCode = false; status = ""; render() }
        body("忘了復原碼，也沒有其他裝置可以幫忙？刪除帳號後重新開始，會產生新的復原碼。雲端上的舊資料會刪除，各裝置上的詞不受影響。", 13f, p.muted)
        button("刪除帳號") { confirmDelete() }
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
            button("重新設定復原碼") {
                Sync.setCode(this, null)
                remoteHasData = true
                status = ""
                render()
            }
        }

        heading("加入新裝置")
        body("在新裝置登入同一個帳號、打開「同步」頁，再用這台掃它顯示的 QR code。", 14f)
        button("掃描新裝置的 QR code") { scanQr() }

        heading("復原碼")
        body("只有所有裝置都遺失、或要手動輸入時才需要。", 13f, p.muted)
        if (showCode) {
            codeBox(code)
            button("複製復原碼") { copy(code) }
            button("隱藏") { showCode = false; render() }
        } else {
            button("查看復原碼") { showCode = true; render() }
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

    private fun syncNow(done: String = "") = background({ Sync.syncNow(this) }) { r ->
        if (r.kind == "wrong_key" && Sync.lastSync(this) == 0L) {
            // a code typed just now that doesn't fit: ask again
            Sync.setCode(this, null)
            remoteHasData = true
            status = "這組復原碼和雲端上的資料對不上，請再檢查一次"
            statusIsError = true
            render()
        } else {
            show(r, done + Sync.describe(r))
        }
    }

    // ---- moving the code by QR code ----

    /** Open the scanner (Play services' UI, QR codes only; no camera permission needed). */
    private fun scanQr() {
        val options = GmsBarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build()
        status = ""
        GmsBarcodeScanning.getClient(this, options).startScan()
            .addOnSuccessListener { b ->
                if (isDestroyed) return@addOnSuccessListener
                val text = b.rawValue
                if (text == null) show(Sync.Result("error\t這不是注音雙拼的 QR code"), "") else scanned(text)
            }
            .addOnFailureListener { e ->
                if (isDestroyed) return@addOnFailureListener
                // Play services fetches the scanner on first use (or right after install)
                val downloading = e is MlKitException && e.errorCode == MlKitException.UNAVAILABLE
                show(Sync.Result("error\t" + if (downloading) "正在下載掃描器，請稍等一下再按一次" else "無法開啟 QR code 掃描器，請稍後再試"), "")
            }
    }

    private fun scanned(qr: String) {
        val token = Sync.token(this) ?: return render()
        val mine = Sync.code(this)
        background({ Sync.Result(Native.syncScan(Sync.BASE, token, qr, mine)) }) { r ->
            val what = r.values.firstOrNull()
            when {
                r.ok && what == "sent" -> show(r, "已傳送，新裝置會自動完成設定")
                r.ok && what == "code" && mine == null -> {
                    received(r.values.getOrNull(1).orEmpty())
                }
                r.ok -> show(r, "這台已經設定好了。要加入新裝置，請掃新裝置上顯示的 QR code。")
                else -> show(Sync.Result("error\t" + scanError(r)), "")
            }
        }
    }

    private fun scanError(r: Sync.Result) = when (r.kind) {
        "other_account" -> "兩台裝置登入的不是同一個帳號"
        "not_our_qr" -> "這不是注音雙拼的 QR code"
        "pair_expired" -> "這個 QR code 已過期，請掃新裝置上最新的 QR code"
        "no_code" -> "這台還沒設定好，不能幫其他裝置加入。請掃已同步裝置上的 QR code。"
        else -> r.message
    }

    // A new device shows a pairing QR code and asks the server every 2 s whether another
    // device has left the code there. The request (its secret key) lives in memory only.
    @Volatile private var pairGen = 0
    private var pairThread: Thread? = null
    /** the pairing request (Native.pairNew) and its QR code */
    @Volatile private var pairState: String? = null
    private var pairQr: Bitmap? = null
    /** a problem reaching the server, under the QR code */
    private var pairNote = ""
    private var onJoinScreen = false
    private var resumed = false

    private fun startPairing() {
        if (pairThread != null) return
        val token = Sync.token(this) ?: return
        val gen = ++pairGen
        pairThread = Thread { pairLoop(token, gen) }.apply {
            isDaemon = true
            start()
        }
    }

    private fun stopPairing() {
        val t = pairThread ?: return
        pairGen++
        pairThread = null
        t.interrupt()
    }

    /** On the main thread, if this loop is still the current one. */
    private fun pairUi(gen: Int, f: () -> Unit) = runOnUiThread { if (gen == pairGen && !isDestroyed) f() }

    private fun pairNoteSet(gen: Int, note: String) = pairUi(gen) {
        if (pairNote != note) {
            pairNote = note
            if (!busy) render()
        }
    }

    private fun pairLoop(token: String, gen: Int) {
        var state = pairState
        var opened = false
        while (gen == pairGen) {
            if (state == null) {
                val parts = Native.pairNew().split('\t', limit = 2)
                val s = parts[0]
                val bmp = qrBitmap(parts.getOrElse(1) { "" })
                state = s
                opened = false
                pairUi(gen) {
                    pairState = s
                    pairQr = bmp
                    if (!busy) render()
                }
            }
            val r = Sync.Result(
                if (opened) Native.syncPairPoll(Sync.BASE, token, state)
                else Native.syncPairOpen(Sync.BASE, token, state),
            )
            if (gen != pairGen) return
            var wait = 2000L
            when {
                r.ok && !opened -> { opened = true; pairNoteSet(gen, "") }
                r.ok -> {
                    val code = r.values.firstOrNull().orEmpty()
                    if (code.isNotEmpty()) {
                        pairUi(gen) { received(code) }
                        return
                    }
                    pairNoteSet(gen, "")
                }
                // the slot lived its 10 minutes: a new QR code, quietly
                r.kind == "pair_expired" -> { state = null; continue }
                r.kind == "not_logged_in" -> {
                    pairUi(gen) { Sync.sessionExpired(this); render() }
                    return
                }
                else -> {
                    pairNoteSet(gen, if (r.kind == "network") "連不上同步伺服器，會自動重試…" else r.message)
                    wait = 5000L
                }
            }
            try {
                Thread.sleep(wait)
            } catch (e: InterruptedException) {
                return
            }
        }
    }

    /** The code arrived (from another device, or a scanned code QR): save it and sync. */
    private fun received(code: String) {
        forgetPairing()
        Sync.setCode(this, code)
        syncNow("已完成設定。")
    }

    private fun forgetPairing() {
        stopPairing()
        pairState = null
        pairQr = null
        pairNote = ""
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
                    (if (code != null) "\n\n之後再登入，可以從其他已同步的裝置加入；沒有其他裝置的話，需要這組復原碼：\n$code" else ""),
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
                    typeCode = false
                    showCode = false
                    plan = null
                    planAsked = false
                    forgetPairing()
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
                        typeCode = false
                        showCode = false
                        plan = null
                        planAsked = false
                        forgetPairing()
                    }
                    show(r, "帳號已刪除")
                }
            }
            .setNegativeButton("取消", null)
            .show()
    }
}
