package im.taiwan.zhuyin

/** 成對括號: what a bracket key does, from the character after the cursor. */
object Pairs {
    val ALL = listOf("「」", "『』", "（）", "《》")

    enum class Action {
        /** both brackets, the cursor between them */
        PAIR,
        /** move past the closing bracket that is already there */
        STEP,
        /** only the opening (pair key) or the closing bracket */
        SINGLE,
    }

    /** what can follow a new pair: punctuation that ends or separates, never ordinary text */
    private const val CLOSING = "，。！？、；：…」』）》〉】〕”’,.!?;:)]}"

    /**
     * [key] is a pair of [ALL] or only its closing bracket; [next] the text after the
     * cursor ("" at the end), or null when the app doesn't say.
     */
    fun action(key: String, next: CharSequence?): Action {
        val c = next?.firstOrNull()
        return when {
            next == null -> Action.SINGLE
            c == key.last() -> Action.STEP
            key.length == 2 && (c == null || c.isWhitespace() || c in CLOSING) -> Action.PAIR
            else -> Action.SINGLE
        }
    }
}
