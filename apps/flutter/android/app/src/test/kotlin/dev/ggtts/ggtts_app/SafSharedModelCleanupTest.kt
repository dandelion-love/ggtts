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

    @Test fun aDeleteThatFailsForADocumentAlreadyGoneCountsAsDeleted() {
        // Android 15's external storage provider threw "Failed to delete" for a partial already gone (#1339).
        deleteOrGone(delete = { throw IllegalStateException("Failed to delete") }, exists = { false }, failure = "x")
        deleteOrGone(delete = { false }, exists = { false }, failure = "x")
        deleteOrGone(delete = { true }, exists = { error("not asked") }, failure = "x")
    }

    @Test fun aDeleteThatFailsWhileTheDocumentIsStillThereIsAnError() {
        val thrown = IllegalStateException("Failed to delete")
        val result = assertThrows(IllegalStateException::class.java) {
            deleteOrGone(delete = { throw thrown }, exists = { true }, failure = "x")
        }
        assertSame(thrown, result)
        val refused = assertThrows(IllegalStateException::class.java) {
            deleteOrGone(delete = { false }, exists = { true }, failure = "cleanup failed")
        }
        assertEquals("cleanup failed", refused.message)
    }

    @Test fun whenPresenceCannotBeReadTheDocumentIsAssumedPresent() {
        val thrown = IllegalStateException("Failed to delete")
        val unreadable = SecurityException("no grant")
        val result = assertThrows(IllegalStateException::class.java) {
            deleteOrGone(delete = { throw thrown }, exists = { throw unreadable }, failure = "x")
        }
        assertSame(thrown, result)
        assertArrayEquals(arrayOf(unreadable), result.suppressed)
    }
}
