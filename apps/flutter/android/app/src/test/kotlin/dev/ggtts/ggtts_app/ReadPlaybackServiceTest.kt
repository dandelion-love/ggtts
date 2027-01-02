package dev.ggtts.ggtts_app

import android.content.pm.ServiceInfo
import android.media.session.PlaybackState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReadPlaybackServiceTest {
    private fun notice(phase: ReadPhase, pausable: Boolean = true) = ReadNotice("Title", "text", phase, pausable)

    @Test
    fun the_buttons_follow_the_read() {
        assertEquals(listOf(ReadCommand.STOP), notice(ReadPhase.PREPARING).commands)
        assertEquals(listOf(ReadCommand.PAUSE, ReadCommand.STOP), notice(ReadPhase.PLAYING).commands)
        assertEquals(listOf(ReadCommand.PLAY, ReadCommand.STOP), notice(ReadPhase.PAUSED).commands)
        assertEquals("audio that can only be stopped", listOf(ReadCommand.STOP), notice(ReadPhase.PLAYING, false).commands)
    }

    @Test
    fun a_press_that_makes_no_sense_now_is_dropped() {
        assertEquals(ReadCommand.PAUSE, notice(ReadPhase.PLAYING).resolve(ReadCommand.PAUSE))
        assertNull("already paused", notice(ReadPhase.PAUSED).resolve(ReadCommand.PAUSE))
        assertNull("already playing", notice(ReadPhase.PLAYING).resolve(ReadCommand.PLAY))
        assertNull("nothing sounds yet", notice(ReadPhase.PREPARING).resolve(ReadCommand.PAUSE))
        for (phase in ReadPhase.entries) assertEquals(ReadCommand.STOP, notice(phase).resolve(ReadCommand.STOP))
    }

    @Test
    fun unplugged_headphones_pause_the_read_or_stop_it_where_it_cannot_pause() {
        assertEquals(ReadCommand.PAUSE, notice(ReadPhase.PLAYING).quiet())
        assertNull("already silent", notice(ReadPhase.PAUSED).quiet())
        assertEquals("before the first sound", ReadCommand.STOP, notice(ReadPhase.PREPARING).quiet())
        assertEquals("a replay", ReadCommand.STOP, notice(ReadPhase.PLAYING, false).quiet())
    }

    @Test
    fun a_read_paused_before_its_service_begins_takes_no_cpu() {
        val state = BackgroundWorkState(BackgroundWorkKind.READ)
        state.hold = WakeHold({}, {})
        state.start("read")
        state.keepAwake(false)
        state.began()
        assertFalse(state.hold!!.held)
        state.keepAwake(true)
        assertTrue("it goes on", state.hold!!.held)
        state.stop()
        state.destroyed()
        state.start("the next read")
        state.began()
        assertTrue("a pause does not outlive its read", state.hold!!.held)
        state.stop()
    }

    @Test
    fun a_second_screens_read_still_ends_when_that_screen_is_left() {
        val (first, second) = Any() to Any()
        val state = BackgroundWork.states.getValue(BackgroundWorkKind.READ)
        try {
            assertTrue("no read has the service", ReadPlayback.silencesOnLeaving(first))
            assertTrue(ReadPlayback.admits(first, "start"))
            state.start("read", first)
            assertFalse("it plays on", ReadPlayback.silencesOnLeaving(first))
            assertFalse("opening the second screen silences nothing", ReadPlayback.silencesOnLeaving(second))
            assertFalse(ReadPlayback.admits(second, "start"))
            assertFalse(ReadPlayback.admits(second, "phase"))
            assertTrue("nothing outside could stop it", ReadPlayback.silencesOnLeaving(second))
            assertFalse(ReadPlayback.admits(second, "stop"))
            assertFalse("its read is over", ReadPlayback.silencesOnLeaving(second))
            assertFalse(ReadPlayback.silencesOnLeaving(first))
        } finally {
            state.ended()
        }
    }

    @Test
    fun a_benchmark_ends_when_its_screen_is_left_whatever_another_screen_plays() {
        val (first, second) = Any() to Any()
        val state = BackgroundWork.states.getValue(BackgroundWorkKind.READ)
        try {
            assertTrue(ReadPlayback.admits(first, "start"))
            state.start("read", first)
            ReadPlayback.alone(second, true)
            assertTrue("the benchmark's own screen is left", ReadPlayback.silencesOnLeaving(second))
            assertFalse("the first screen's read plays on", ReadPlayback.silencesOnLeaving(first))
            ReadPlayback.alone(second, false)
            assertFalse("it is done", ReadPlayback.silencesOnLeaving(second))
            state.ended()
            ReadPlayback.alone(first, true)
            assertTrue(ReadPlayback.silencesOnLeaving(first))
            assertFalse("the other screen has nothing to silence", ReadPlayback.silencesOnLeaving(second))
            ReadPlayback.gone(first)
            assertTrue("a screen that is gone holds nothing", ReadPlayback.silencesOnLeaving(second))
        } finally {
            ReadPlayback.gone(first)
            ReadPlayback.gone(second)
            state.ended()
        }
    }

    @Test
    fun the_media_session_says_what_can_be_done() {
        val playPause = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE
        assertEquals(PlaybackState.ACTION_STOP, notice(ReadPhase.PREPARING).sessionActions)
        assertEquals(PlaybackState.ACTION_STOP or playPause, notice(ReadPhase.PLAYING).sessionActions)
        assertEquals(PlaybackState.ACTION_STOP or playPause, notice(ReadPhase.PAUSED).sessionActions)
        assertEquals(PlaybackState.STATE_BUFFERING, notice(ReadPhase.PREPARING).sessionState)
        assertEquals(PlaybackState.STATE_PLAYING, notice(ReadPhase.PLAYING).sessionState)
        assertEquals(PlaybackState.STATE_PAUSED, notice(ReadPhase.PAUSED).sessionState)
    }

    @Test
    fun names_from_the_reader_and_the_notification_are_understood() {
        for (phase in ReadPhase.entries) assertEquals(phase, ReadPhase.of(phase.name.lowercase()))
        assertEquals("an unknown phase offers only Stop", ReadPhase.PREPARING, ReadPhase.of("rewinding"))
        for (command in ReadCommand.entries) assertEquals(command, ReadCommand.of(command.action))
        assertNull("the service's own start is no button", ReadCommand.of(null))
        assertEquals(ReadPlaybackService.NAME, BackgroundWorkKind.READ.channel)
        for (sdk in listOf(29, 34, 36)) {
            assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, BackgroundWorkKind.READ.serviceType(sdk))
        }
    }

    @Test
    fun a_read_holds_the_cpu_while_it_sounds_and_lets_the_phone_sleep_while_paused() {
        var taken = 0
        var released = 0
        val state = BackgroundWorkState(BackgroundWorkKind.READ)
        state.hold = WakeHold({ taken++ }, { released++ })
        state.keepAwake(true)
        assertEquals("nothing runs yet", 0, taken)
        assertTrue(state.start("read"))
        state.keepAwake(true)
        assertEquals("the service has not begun", 0, taken)
        state.began()
        assertEquals(1, taken)
        state.keepAwake(notice(ReadPhase.PAUSED).needsCpu)
        assertFalse(state.hold!!.held)
        state.keepAwake(notice(ReadPhase.PLAYING).needsCpu)
        assertTrue(state.hold!!.held)
        state.stop()
        assertEquals("every hold is released", taken, released)
        state.keepAwake(true)
        assertFalse("a late update takes nothing", state.hold!!.held)
    }

    @Test
    fun only_the_screen_that_reads_ends_the_read() {
        val (first, second) = Any() to Any()
        val state = BackgroundWorkState(BackgroundWorkKind.READ)
        state.start("read", first)
        assertTrue(state.belongsTo(first))
        assertFalse(state.belongsTo(second))
    }
}
