package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class PresentationRecoveryTest {
    @Test fun audio_track_timestamp_uses_only_the_documented_low_word() {
        assertEquals(0xffffffffL, audioTrackTimestampFrame(-1L))
        assertEquals(123L, audioTrackTimestampFrame(0x123456780000007bL))
        assertEquals(0x80000000L, audioTrackTimestampFrame(0x80000000L))
    }

    @Test fun requires_two_fresh_advancing_post_fence_timestamps() {
        val recovery = PresentationRecovery(routeId = 3, fence = 100, maxAgeNanos = 100)
        assertNull(recovery.observe(3, 100, 110, 100, 10, 10))
        assertNull(recovery.observe(3, 105, 110, 102, 20, 20))
        assertEquals(104L, recovery.observe(3, 106, 110, 104, 30, 30))
        assertEquals(104L, recovery.observe(3, 106, 110, 104, 30, 31))
    }

    @Test fun waits_for_audio_already_in_flight_at_the_fence() {
        val recovery = PresentationRecovery(routeId = 3, fence = 100, maxAgeNanos = 100)
        assertNull(recovery.observe(3, 80, 100, 79, 10, 10))
        assertNull(recovery.observe(3, 100, 100, 99, 20, 20))
        assertNull(recovery.observe(3, 105, 110, 102, 30, 30))
        assertEquals(104L, recovery.observe(3, 106, 110, 104, 40, 40))
    }

    @Test fun future_stale_and_committed_frames_restart_warmup() {
        val recovery = PresentationRecovery(routeId = 3, fence = 100, maxAgeNanos = 10)
        assertNull(recovery.observe(3, 105, 120, 102, 10, 10))
        assertNull(recovery.observe(3, 106, 120, 104, 30, 20))
        assertNull(recovery.observe(3, 106, 120, 104, 10, 30))
        assertNull(recovery.observe(3, 106, 120, 108, 30, 30))
        assertNull(recovery.observe(3, 110, 120, 107, 40, 40))
        assertEquals(109L, recovery.observe(3, 110, 120, 109, 45, 45))
    }

    @Test fun route_change_and_counter_regression_fail_the_epoch() {
        val reroute = PresentationRecovery(routeId = 3, fence = 0)
        assertNull(reroute.observe(3, 10, 20, 5, 10, 10))
        assertNull(reroute.observe(4, 12, 20, 6, 20, 20))
        assertNull(reroute.observe(3, 14, 20, 8, 30, 30))
        val regression = PresentationRecovery(routeId = 3, fence = 0)
        assertNull(regression.observe(3, 10, 20, 5, 10, 10))
        assertNull(regression.observe(3, 9, 20, 6, 20, 20))
        assertNull(regression.observe(3, 14, 20, 8, 30, 30))
    }

    @Test fun impossible_frame_or_timestamp_order_fails_the_epoch() {
        val beyondSubmitted = PresentationRecovery(routeId = 3, fence = 0)
        assertNull(beyondSubmitted.observe(3, 10, 20, 21, 10, 10))
        assertNull(beyondSubmitted.observe(3, 12, 20, 8, 20, 20))
        val backwardsTime = PresentationRecovery(routeId = 3, fence = 0)
        assertNull(backwardsTime.observe(3, 10, 20, 5, 10, 10))
        assertNull(backwardsTime.observe(3, 12, 20, 6, 9, 20))
        assertNull(backwardsTime.observe(3, 14, 20, 8, 30, 30))
    }
}
