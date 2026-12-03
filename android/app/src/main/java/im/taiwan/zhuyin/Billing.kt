package im.taiwan.zhuyin

import android.app.Activity
import android.os.Handler
import android.os.Looper
import com.android.billingclient.api.AcknowledgePurchaseParams
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.PendingPurchasesParams
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.PurchasesUpdatedListener
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams

/**
 * 同步方案 with Google Play Billing: list the plans (Play's localized prices and free trial),
 * buy, and 恢復購買. Every purchase goes to the sync server, which checks it with Google; it is
 * acknowledged only after the server took it (Play refunds purchases left unacknowledged for
 * 3 days, so a failed report is retried the next time the screen connects).
 *
 * Callbacks arrive on the main thread.
 */
class Billing(
    private val activity: Activity,
    /** plans or status changed: redraw */
    private val changed: () -> Unit,
    /** the server's answer for a reported purchase ("ok\t…" plan, or an error) */
    private val reported: (Sync.Result) -> Unit,
) : PurchasesUpdatedListener {
    companion object {
        /** yearly first: the main plan. Same ids as the App Store; base plans "yearly" / "monthly". */
        val PRODUCT_IDS = listOf("im.taiwan.zhuyin.sync.yearly", "im.taiwan.zhuyin.sync.monthly")

        /** "P1Y" → "年", "P1M" → "月", "P3M" → "3 個月" (after a price). */
        fun per(iso: String): String = when (iso) {
            "P1Y" -> "年"
            "P1M" -> "月"
            "P1W" -> "週"
            else -> period(iso)
        }

        /** "P2W" → "2 週", "P7D" → "7 天", "P1M" → "1 個月". */
        fun period(iso: String): String {
            val m = Regex("^P(\\d+)([DWMY])$").find(iso) ?: return iso
            val unit = when (m.groupValues[2]) { "D" -> "天"; "W" -> "週"; "M" -> "個月"; else -> "年" }
            return "${m.groupValues[1]} $unit"
        }
    }

    class Plan(
        val id: String,
        val price: String,
        val per: String,
        /** "免費試用 2 週" if Play offers this user a trial */
        val trial: String?,
        val details: ProductDetails,
        val offerToken: String,
    ) {
        val yearly get() = id == PRODUCT_IDS[0]
    }

    var plans: List<Plan> = emptyList()
        private set
    var loading = false
        private set
    var error: String? = null
        private set

    private val main = Handler(Looper.getMainLooper())
    private val client = BillingClient.newBuilder(activity)
        .setListener(this)
        .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build())
        .enableAutoServiceReconnection()
        .build()
    private var connected = false
    private val waiting = mutableListOf<() -> Unit>()

    private fun connected(then: () -> Unit) {
        if (connected) return then()
        waiting += then
        if (waiting.size > 1) return
        client.startConnection(object : BillingClientStateListener {
            override fun onBillingSetupFinished(r: BillingResult) {
                main.post {
                    val then = waiting.toList()
                    waiting.clear()
                    if (r.responseCode == BillingClient.BillingResponseCode.OK) {
                        connected = true
                        then.forEach { it() }
                    } else {
                        error = "無法連上 Google Play（${r.responseCode}）：${r.debugMessage}"
                        loading = false
                        changed()
                    }
                }
            }

            override fun onBillingServiceDisconnected() {
                connected = false // auto reconnection handles the next call
            }
        })
    }

    fun loadPlans() {
        if (loading || plans.isNotEmpty()) return
        loading = true
        error = null
        changed()
        connected {
            val params = QueryProductDetailsParams.newBuilder().setProductList(
                PRODUCT_IDS.map {
                    QueryProductDetailsParams.Product.newBuilder().setProductId(it)
                        .setProductType(BillingClient.ProductType.SUBS).build()
                },
            ).build()
            client.queryProductDetailsAsync(params) { r, result ->
                val found = result.productDetailsList
                main.post {
                    loading = false
                    if (r.responseCode != BillingClient.BillingResponseCode.OK) {
                        error = "無法取得訂閱方案（${r.responseCode}）"
                    } else {
                        plans = PRODUCT_IDS.mapNotNull { id -> found.firstOrNull { it.productId == id }?.let(::plan) }
                        if (plans.isEmpty()) error = "目前無法取得訂閱方案，請稍後再試。"
                    }
                    changed()
                }
            }
        }
    }

    /** The offer to buy: a trial this user can get, else the base plan. Price = the recurring phase. */
    private fun plan(d: ProductDetails): Plan? {
        val offers = d.subscriptionOfferDetails ?: return null
        val pick = offers.firstOrNull { o -> o.pricingPhases.pricingPhaseList.firstOrNull()?.priceAmountMicros == 0L }
            ?: offers.firstOrNull { it.offerId == null }
            ?: offers.first()
        val phases = pick.pricingPhases.pricingPhaseList
        val recurring = phases.last()
        val first = phases.first()
        val trial = if (phases.size > 1 && first.priceAmountMicros == 0L) "免費試用 ${period(first.billingPeriod)}" else null
        return Plan(d.productId, recurring.formattedPrice, per(recurring.billingPeriod), trial, d, pick.offerToken)
    }

    fun buy(plan: Plan) {
        connected {
            val params = BillingFlowParams.newBuilder().setProductDetailsParamsList(
                listOf(
                    BillingFlowParams.ProductDetailsParams.newBuilder()
                        .setProductDetails(plan.details).setOfferToken(plan.offerToken).build(),
                ),
            ).build()
            val r = client.launchBillingFlow(activity, params)
            if (r.responseCode != BillingClient.BillingResponseCode.OK) {
                reported(Sync.Result("error\t無法開始購買（${r.responseCode}）"))
            }
        }
    }

    override fun onPurchasesUpdated(r: BillingResult, purchases: MutableList<Purchase>?) {
        main.post {
            when (r.responseCode) {
                BillingClient.BillingResponseCode.OK -> purchases.orEmpty().forEach(::report)
                BillingClient.BillingResponseCode.USER_CANCELED -> Unit
                BillingClient.BillingResponseCode.ITEM_ALREADY_OWNED -> restore()
                else -> reported(Sync.Result("error\t購買沒有完成（${r.responseCode}）：${r.debugMessage}"))
            }
        }
    }

    /**
     * 恢復購買 (and the retry for unreported purchases): this Google account's current
     * subscriptions, sent to the server. `quiet`: only report, no message if there are none.
     */
    fun restore(quiet: Boolean = false) {
        connected {
            val params = QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.SUBS).build()
            client.queryPurchasesAsync(params) { r, purchases ->
                main.post {
                    val ours = purchases.filter { p -> p.products.any { it in PRODUCT_IDS } }
                    when {
                        r.responseCode != BillingClient.BillingResponseCode.OK ->
                            if (!quiet) reported(Sync.Result("error\t無法查詢 Google Play 的購買紀錄（${r.responseCode}）"))
                        quiet -> ours.filter { !it.isAcknowledged }.forEach(::report)
                        ours.isEmpty() -> reported(Sync.Result("error\t這個 Google 帳號沒有有效的同步方案訂閱。"))
                        else -> ours.forEach(::report)
                    }
                }
            }
        }
    }

    private fun report(p: Purchase) {
        if (p.purchaseState == Purchase.PurchaseState.PENDING) {
            reported(Sync.Result("error\t付款處理中，完成後會自動開通。"))
            return
        }
        if (p.purchaseState != Purchase.PurchaseState.PURCHASED) return
        val product = p.products.firstOrNull { it in PRODUCT_IDS } ?: return
        val token = Sync.token(activity) ?: return // reported after signing in
        Thread {
            val r = Sync.Result(Native.syncReportGoogle(Sync.BASE, token, product, p.purchaseToken))
            main.post {
                if (r.ok && !p.isAcknowledged) {
                    val ack = AcknowledgePurchaseParams.newBuilder().setPurchaseToken(p.purchaseToken).build()
                    client.acknowledgePurchase(ack) { _ -> } // if it fails, the next restore(quiet) retries
                }
                reported(r)
            }
        }.start()
    }

    fun end() = client.endConnection()
}
