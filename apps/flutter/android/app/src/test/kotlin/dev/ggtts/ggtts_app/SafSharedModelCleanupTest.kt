package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class SafSharedModelCleanupTest {
    @Test fun closeFailureDoesNotPreventDeletingTemporaryDocument() {
        val failure = IllegalStateException("close failed")
        var deleted = false
        val result = assertThrows(IllegalStateException::class.java) {
            closeAndDiscard(close = { throw failure }, discard = { deleted = true })
        }
        assertSame(failure, result)
        assertTrue(deleted)
    }

    @Test fun reportsBothFailuresWithoutLosingEither() {
        val close = IllegalStateException("close failed")
        val delete = IllegalArgumentException("delete failed")
        val result = assertThrows(IllegalStateException::class.java) {
            closeAndDiscard(close = { throw close }, discard = { throw delete })
        }
        assertSame(close, result)
        assertArrayEquals(arrayOf(delete), result.suppressed)
    }
}
