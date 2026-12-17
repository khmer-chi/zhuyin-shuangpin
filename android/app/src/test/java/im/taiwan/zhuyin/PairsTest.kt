package im.taiwan.zhuyin

import im.taiwan.zhuyin.Pairs.Action.PAIR
import im.taiwan.zhuyin.Pairs.Action.SINGLE
import im.taiwan.zhuyin.Pairs.Action.STEP
import org.junit.Assert.assertEquals
import org.junit.Test

class PairsTest {
    @Test fun pairsBeforeNothingSpaceOrClosingPunctuation() {
        for (key in Pairs.ALL) for (next in listOf("", " ", "\n", "　", "，", "。", "！", "？", "、", "；", "：")) {
            assertEquals("$key before '$next'", PAIR, Pairs.action(key, next))
        }
        assertEquals(PAIR, Pairs.action("『』", "」"))
        assertEquals(PAIR, Pairs.action("「」", "）"))
    }

    @Test fun onlyTheOpeningBracketBeforeText() {
        for (next in listOf("中", "a", "1", "「", "（", "ㄅ", "😀")) {
            assertEquals("before '$next'", SINGLE, Pairs.action("「」", next))
        }
    }

    @Test fun stepsPastTheSameClosingBracket() {
        for (key in Pairs.ALL) {
            assertEquals(STEP, Pairs.action(key, key.substring(1)))
            assertEquals(STEP, Pairs.action(key.substring(1), key.substring(1)))
        }
        assertEquals(SINGLE, Pairs.action("」", "』"))
        assertEquals(SINGLE, Pairs.action("」", ""))
    }

    @Test fun unknownTextIsNeverPaired() {
        assertEquals(SINGLE, Pairs.action("「」", null))
        assertEquals(SINGLE, Pairs.action("」", null))
    }
}
