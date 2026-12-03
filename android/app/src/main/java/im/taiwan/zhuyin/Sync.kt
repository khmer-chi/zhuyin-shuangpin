package im.taiwan.zhuyin

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * 同步: the session token and recovery code (encrypted with an Android Keystore key,
 * in private SharedPreferences), and running a sync in the background.
 */
object Sync {
    const val BASE = "https://sync.zhuyin.taiwan.im"
    /** Google's WEB client id: the server checks the ID token's audience against it. */
    const val GOOGLE_SERVER_CLIENT_ID = "999109964231-9r6b7gvanq9ib09sn7346bk5eb59fl3p.apps.googleusercontent.com"
    /** a quiet sync when the settings screen opens, at most this often */
    private const val QUIET_EVERY_MS = 10 * 60 * 1000L

    /** A JNI result: "ok\t…" or "<kind>\t<message>". */
    class Result(raw: String) {
        private val parts = raw.split('\t')
        val ok = parts[0] == "ok"
        val kind = parts[0]
        /** fields after "ok" */
        val values = parts.drop(1)
        val message = if (ok) "" else parts.getOrElse(1) { kind }
    }

    /** The account's sync plan (GET /v1/me, see sync/src/purchase.ts). */
    data class Plan(
        val subscribed: Boolean,
        /** ms since the epoch, 0 if none */
        val expires: Long,
        /** "google", "apple", "" */
        val platform: String,
        val productId: String,
        /** the server needs a subscription for syncing */
        val required: Boolean,
    ) {
        /** show the plans instead of syncing */
        val needed get() = required && !subscribed

        companion object {
            /** From a syncMe / syncReportGoogle result; null if it is an error. */
            fun of(r: Result): Plan? {
                if (!r.ok || r.values.size < 5) return null
                val v = r.values
                return Plan(v[0] == "1", v[1].toLongOrNull() ?: 0L, v[2], v[3], v[4] == "1")
            }
        }
    }

    private fun prefs(c: Context) = c.getSharedPreferences("sync", Context.MODE_PRIVATE)

    // ---- secrets (Keystore AES-GCM; the key never leaves the device's keystore) ----

    private const val KEY_ALIAS = "zsp-sync"

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
        )
        return gen.generateKey()
    }

    private fun putSecret(c: Context, name: String, value: String?) {
        if (value == null) {
            prefs(c).edit().remove(name).apply()
            return
        }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key()) }
        val blob = cipher.iv + cipher.doFinal(value.toByteArray())
        prefs(c).edit().putString(name, Base64.encodeToString(blob, Base64.NO_WRAP)).apply()
    }

    private fun getSecret(c: Context, name: String): String? {
        val stored = prefs(c).getString(name, null) ?: return null
        return try {
            val blob = Base64.decode(stored, Base64.NO_WRAP)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, blob, 0, 12))
            String(cipher.doFinal(blob, 12, blob.size - 12))
        } catch (e: Exception) {
            null // keystore key gone (e.g. restored to another phone): sign in again
        }
    }

    fun token(c: Context) = getSecret(c, "token")
    fun code(c: Context) = getSecret(c, "code")
    fun account(c: Context) = getSecret(c, "account")
    fun signedIn(c: Context) = token(c) != null
    /** signed in and the recovery code is set: syncing works */
    fun ready(c: Context) = token(c) != null && code(c) != null

    fun signIn(c: Context, token: String, account: String?) {
        putSecret(c, "token", token)
        putSecret(c, "account", account)
    }

    fun setCode(c: Context, code: String?) = putSecret(c, "code", code)

    /** Forget everything about the account on this device (local words stay). */
    fun clear(c: Context) {
        prefs(c).edit().clear().apply()
    }

    /** The server said the session is gone: keep the code, ask for a new sign-in. */
    fun sessionExpired(c: Context) = putSecret(c, "token", null)

    fun lastSync(c: Context) = prefs(c).getLong("last_sync", 0L)

    // ---- syncing ----

    /** Blocking. Records the time on success and drops a session the server no longer knows. */
    fun syncNow(c: Context): Result {
        Native.ensure(c)
        val token = token(c) ?: return Result("not_logged_in\t請先登入")
        val code = code(c) ?: return Result("bad_code\t請先設定復原碼")
        val r = Result(Native.syncNow(BASE, token, code))
        when {
            r.ok -> prefs(c).edit().putLong("last_sync", System.currentTimeMillis()).apply()
            r.kind == "not_logged_in" -> sessionExpired(c)
        }
        return r
    }

    /** What a successful sync did, for the user. */
    fun describe(r: Result): String {
        if (!r.ok) return r.message
        val down = r.values.getOrNull(0) == "1"
        val up = r.values.getOrNull(1) == "1"
        return when {
            down && up -> "已同步：收到其他裝置學過的詞，也上傳了這台的新詞"
            down -> "已同步：收到其他裝置學過的詞"
            up -> "已同步：上傳了這台學過的詞"
            else -> "已同步，沒有新的詞"
        }
    }

    @Volatile private var running = false

    /** Sync in the background if signed in and it has been a while; `done` runs on the main thread. */
    fun quietSync(c: Context, done: (Result) -> Unit = {}) {
        if (running || !ready(c) || System.currentTimeMillis() - lastSync(c) < QUIET_EVERY_MS) return
        running = true
        val app = c.applicationContext
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        Thread {
            val r = try { syncNow(app) } finally { running = false }
            main.post { done(r) }
        }.start()
    }
}
