package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class PendingDocumentGrantsTest {
    @Test fun retains_saved_and_preexisting_grants_and_releases_only_unsaved_new_ones() {
        val released = mutableListOf<String>()
        val grants = PendingDocumentGrants { released.add(it) }
        grants.acquired("old", alreadyGranted = true)
        grants.acquired("saved", alreadyGranted = false)
        grants.acquired("discarded", alreadyGranted = false)
        grants.acquired("discarded", alreadyGranted = true)
        grants.settle(setOf("saved"))
        assertEquals(listOf("discarded"), released)
        grants.settle(emptySet())
        assertEquals(listOf("discarded"), released)
    }

    @Test fun a_failed_release_can_be_retried() {
        var attempts = 0
        val grants = PendingDocumentGrants { if (++attempts == 1) error("provider unavailable") }
        grants.acquired("document", alreadyGranted = false)
        assertThrows(IllegalStateException::class.java) { grants.settle(emptySet()) }
        grants.settle(emptySet())
        assertEquals(2, attempts)
    }
}
