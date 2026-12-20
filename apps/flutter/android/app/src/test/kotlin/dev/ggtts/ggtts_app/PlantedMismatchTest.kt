package dev.ggtts.ggtts_app

import org.junit.Assert.assertEquals
import org.junit.Test

// PLANTED, reverted in the next commit: shows the CI step goes red on a failing Kotlin unit test.
class PlantedMismatchTest {
    @Test
    fun a_planted_mismatch_fails() {
        assertEquals("planted sha256", "the file's sha256")
    }
}
