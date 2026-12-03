package im.taiwan.zhuyin

import android.content.Context
import java.io.File

/** The Rust core (crates/zsp-android). One engine per process, shared by the IME and the settings screen. */
object Native {
    init {
        System.loadLibrary("zsp_android")
    }

    @JvmStatic external fun init(resourceDir: String, userDir: String): Boolean
    @JvmStatic external fun input(key: Int): Boolean
    @JvmStatic external fun backspace(): Boolean
    @JvmStatic external fun isComposing(): Boolean
    @JvmStatic external fun cancel()
    @JvmStatic external fun preedit(): String
    /** Candidates joined by '\n'. */
    @JvmStatic external fun candidates(limit: Int): String
    /** The committed text once everything is chosen, else null. */
    @JvmStatic external fun select(index: Int): String?
    @JvmStatic external fun commit(): String
    @JvmStatic external fun commitRaw(): String
    @JvmStatic external fun moveFocus(delta: Int): Boolean
    @JvmStatic external fun forget(index: Int): Boolean
    /** Focused word in the preedit as start shl 32 or len (UTF-16 units), or -1. */
    @JvmStatic external fun focusRange(): Long
    @JvmStatic external fun setScheme(id: String): Boolean
    @JvmStatic external fun reloadSettings()
    @JvmStatic external fun currentScheme(): String
    /** "id\tname" per line. */
    @JvmStatic external fun schemes(): String
    /** "key\tinitials\tfinals" per line. */
    @JvmStatic external fun keyLabels(id: String): String

    /** Start a drill word: "han\tzhuyin\tkeys" per character, or null if this scheme can't type it. */
    @JvmStatic external fun drillStart(text: String, reading: String): String?
    /** 0 ignored, 1 right, 2 character done, 3 word done; wrong key: minus the wanted key. */
    @JvmStatic external fun drillPress(key: Int): Int
    @JvmStatic external fun drillExpected(): Int

    // 同步 (blocking network calls: never on the main thread). Results are "ok\t…" or
    // "<error kind>\t<message>"; see crates/zsp-android/src/sync.rs.
    /** "ok\t<session token>". */
    @JvmStatic external fun syncLogin(base: String, provider: String, idToken: String): String
    /** A new recovery code, "XXXX-XXXX-…". */
    @JvmStatic external fun syncNewCode(): String
    /** A typed recovery code in display form, or null if mistyped. */
    @JvmStatic external fun syncNormalizeCode(text: String): String?
    /** "ok\t1" if the account already has synced data. */
    @JvmStatic external fun syncHasData(base: String, token: String): String
    /** "ok\t<downloaded 0/1>\t<uploaded 0/1>"; merges into the live engine and saves user.json. */
    @JvmStatic external fun syncNow(base: String, token: String, code: String): String
    @JvmStatic external fun syncLogout(base: String, token: String): String
    @JvmStatic external fun syncDeleteAccount(base: String, token: String): String
    /** The sync plan: "ok\t<subscribed 0/1>\t<expires ms>\t<platform>\t<product id>\t<required 0/1>". */
    @JvmStatic external fun syncMe(base: String, token: String): String
    /** Report a Play subscription purchase for the server to verify; the plan after, like syncMe. */
    @JvmStatic external fun syncReportGoogle(base: String, token: String, productId: String, purchaseToken: String): String

    @Volatile private var ready = false

    /** Copy dict.bin / lm.bin out of the APK (mmap needs a real file) and start the engine. */
    @Synchronized
    fun ensure(context: Context) {
        if (ready) return
        val res = File(context.filesDir, "res").apply { mkdirs() }
        val stamp = File(res, "version")
        val version = context.packageManager.getPackageInfo(context.packageName, 0).longVersionCode.toString() +
            "-" + context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime
        if (!stamp.exists() || stamp.readText() != version) {
            for (name in listOf("dict.bin", "lm.bin")) {
                val tmp = File(res, "$name.tmp")
                try {
                    context.assets.open(name).use { input -> tmp.outputStream().use { input.copyTo(it) } }
                    tmp.renameTo(File(res, name))
                } catch (e: java.io.IOException) {
                    tmp.delete() // missing asset: the core falls back to its small sample dictionary
                }
            }
            stamp.writeText(version)
        }
        ready = init(res.absolutePath, context.filesDir.absolutePath)
    }
}
