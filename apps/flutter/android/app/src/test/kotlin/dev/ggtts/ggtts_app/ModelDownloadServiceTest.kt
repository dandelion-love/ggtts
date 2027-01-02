package dev.ggtts.ggtts_app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelDownloadServiceTest {
    @Test
    fun the_notification_shows_whole_megabytes_and_a_bar() {
        // Rounded as the reader's screen rounds them: 1,517,531,200 bytes is 1518 MB there too.
        assertEquals("859 / 1518 MB", ModelDownloadNotice.figures(859_400_000, 1_517_531_200))
        assertEquals("0 / 1 MB", ModelDownloadNotice.figures(499_999, 500_000))
        assertEquals(56, ModelDownloadNotice.percent(859_400_000, 1_517_531_200))
        assertEquals(100, ModelDownloadNotice.percent(1_517_531_200, 1_517_531_200))
        // An unknown size is an indeterminate bar and the bytes alone.
        assertNull(ModelDownloadNotice.percent(5_000_000, 0))
        assertEquals("5 MB", ModelDownloadNotice.figures(5_000_000, 0))
        // A count past the size never draws past the end, and a negative one never before the start.
        assertEquals(100, ModelDownloadNotice.percent(2_000, 1_000))
        assertEquals(0, ModelDownloadNotice.percent(-5, 1_000))
    }

    @Test
    fun the_notification_permission_is_asked_only_where_android_has_it_and_it_is_missing() {
        assertTrue(ModelDownloadNotice.asksPermission(33, granted = false))
        assertFalse(ModelDownloadNotice.asksPermission(33, granted = true))
        assertFalse(ModelDownloadNotice.asksPermission(32, granted = false))
    }

    @Test
    fun the_service_starts_once_updates_while_running_and_stops_once() {
        val state = BackgroundWorkState()
        assertFalse("no progress before a start", state.accepts())
        assertFalse("a stop with nothing running does nothing", state.stop())
        assertTrue("the first start starts the service", state.start("VoxCPM2 2B"))
        assertTrue(state.accepts())
        assertFalse("a second start only retitles", state.start("VoxCPM2 2B, decoder"))
        assertEquals("VoxCPM2 2B, decoder", state.title)
        state.began()
        assertTrue("the stop ends it", state.stop())
        assertFalse(state.accepts())
        assertFalse("a second stop does nothing", state.stop())
        assertTrue("a later download starts it again", state.start("Kitten"))
    }

    @Test
    fun a_service_that_ended_on_its_own_is_started_again_by_the_next_download() {
        // Android 15 ends a dataSync service at its daily limit (onTimeout), or the system destroys it (onDestroy):
        // the next download must start the service, not only retitle one that is gone.
        val state = BackgroundWorkState()
        assertTrue(state.start("VoxCPM2 2B"))
        state.ended()
        assertFalse(state.accepts())
        assertTrue("the next start starts the service", state.start("VoxCPM2 2B"))
        state.began()
        assertTrue(state.stop())
    }

    @Test
    fun a_stop_before_the_service_is_in_the_foreground_leaves_it_to_stop_itself() {
        // With no network a download can fail at once. Android ends an app that stops the service that early.
        val state = BackgroundWorkState(BackgroundWorkKind.UPDATE)
        assertTrue(state.start("ggtts 1.1.10"))
        assertFalse(state.stop())
        state.began()
        assertFalse("the service sees that nothing runs", state.running)
        state.destroyed()
        assertTrue(state.start("ggtts 1.1.10"))
    }

    @Test
    fun work_ends_with_the_screen_that_started_it_and_no_other() {
        val (first, second) = Any() to Any()
        val state = BackgroundWorkState(BackgroundWorkKind.EXPORT)
        assertTrue(state.start("The Outing", first))
        assertTrue(state.belongsTo(first))
        assertFalse(state.belongsTo(second))
        state.began()
        assertTrue(state.stop())
        assertFalse(state.belongsTo(first))
        assertTrue(state.start("Another", second))
        state.destroyed() // the first service
        assertTrue(state.belongsTo(second))
    }

    @Test
    fun a_download_started_while_the_last_service_goes_away_keeps_running() {
        val state = BackgroundWorkState()
        assertTrue(state.start("VoxCPM2 2B"))
        state.began()
        assertTrue(state.stop())
        assertTrue(state.start("Kitten"))
        state.destroyed() // the first service
        assertTrue("the second download still takes progress", state.accepts())
        assertFalse("its service is not there yet, and stops itself", state.stop())
        assertTrue(state.start("Kitten"))
        state.began()
        assertTrue(state.stop())
        state.destroyed()
        assertFalse(state.accepts())
    }

    @Test
    fun the_export_starts_once_updates_while_running_and_stops_once_apart_from_a_download() {
        val download = BackgroundWork.states.getValue(BackgroundWorkKind.DOWNLOAD)
        val export = BackgroundWork.states.getValue(BackgroundWorkKind.EXPORT)
        assertTrue("the export starts its own service", export.start("The Outing"))
        assertFalse("a download is not started by an export", download.accepts())
        assertTrue("a download beside it starts its own", download.start("VoxCPM2 2B"))
        export.began()
        download.began()
        assertFalse("a second export start only retitles", export.start("The Outing, again"))
        assertTrue(export.accepts())
        assertTrue("the download's stop ends only the download", download.stop())
        assertTrue("the export still takes progress", export.accepts())
        export.ended()
        assertFalse("an export ended by Android takes no progress", export.accepts())
        assertTrue("the next export starts it again", export.start("The Outing"))
        export.began()
        assertTrue(export.stop())
        assertFalse(export.stop())
    }

    @Test
    fun an_export_is_media_processing_on_android_15_and_data_sync_before() {
        val mediaProcessing = android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING
        val dataSync = android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
        assertEquals(mediaProcessing, BackgroundWorkKind.EXPORT.serviceType(35))
        assertEquals(mediaProcessing, BackgroundWorkKind.EXPORT.serviceType(36))
        assertEquals(dataSync, BackgroundWorkKind.EXPORT.serviceType(34))
        assertEquals(dataSync, BackgroundWorkKind.DOWNLOAD.serviceType(35))
        assertEquals(dataSync, BackgroundWorkKind.DOWNLOAD.serviceType(29))
    }

    @Test
    fun each_kind_writes_its_own_figures_unless_the_reader_sent_words() {
        assertEquals("859 / 1518 MB", BackgroundWorkKind.DOWNLOAD.figures(859_400_000, 1_517_531_200, null))
        assertEquals("2 / 5", BackgroundWorkKind.EXPORT.figures(2, 5, null))
        assertEquals("", BackgroundWorkKind.EXPORT.figures(0, 0, null))
        assertEquals("2 of 5 chapters ready", BackgroundWorkKind.EXPORT.figures(2, 5, "2 of 5 chapters ready"))
        assertEquals("2 / 5", BackgroundWorkKind.EXPORT.figures(2, 5, " "))
        assertEquals("the two notices never replace each other",
            2 * BackgroundWorkKind.entries.size,
            BackgroundWorkKind.entries.flatMap { listOf(it.notificationId, it.pausedNotificationId) }.toSet().size)
        assertEquals(4, BackgroundWorkKind.entries.map { it.channelId }.toSet().size)
        assertEquals(ModelDownloadService.NAME, BackgroundWorkKind.DOWNLOAD.channel)
        assertEquals(AudiobookExportService.NAME, BackgroundWorkKind.EXPORT.channel)
        // An update of the app is a download like a model's, on its own channel.
        assertEquals("110 / 220 MB", BackgroundWorkKind.UPDATE.figures(110_000_000, 220_000_000, null))
        assertEquals(AppUpdateDownloadService.NAME, BackgroundWorkKind.UPDATE.channel)
        assertEquals(android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            BackgroundWorkKind.UPDATE.serviceType(36))
        assertFalse(BackgroundWorkKind.UPDATE.keepsCpuAwake)
    }

    /** An export's state with a counting hold, as the service gives it on Android. */
    private fun exportWithHold(): Triple<BackgroundWorkState, IntArray, IntArray> {
        val taken = intArrayOf(0)
        val released = intArrayOf(0)
        val state = BackgroundWorkState(BackgroundWorkKind.EXPORT)
        state.hold = WakeHold({ taken[0]++ }, { released[0]++ })
        return Triple(state, taken, released)
    }

    @Test
    fun an_export_holds_the_cpu_for_exactly_its_life_and_releases_it_on_every_exit() {
        // Each way an export ends: finished or Stop or a failure (all a stop from the reader), Android's daily limit,
        // and the system destroying the service.
        val exits = mapOf<String, (BackgroundWorkState) -> Unit>(
            "stop" to { it.stop() },
            "timeout" to { it.timedOut() },
            "destroyed" to { it.destroyed() },
        )
        for ((exit, end) in exits) {
            val (state, taken, released) = exportWithHold()
            assertTrue(state.start("The Outing"))
            state.began()
            state.began() // a second start command takes nothing more
            assertEquals(exit, 1, taken[0])
            assertTrue(exit, state.hold!!.held)
            end(state)
            assertEquals(exit, 1, released[0])
            assertFalse(exit, state.hold!!.held)
            // A later exit, or a stop after the timeout, releases nothing twice.
            state.stop()
            state.ended()
            assertEquals(exit, 1, released[0])
            // The next export takes it again.
            assertTrue(state.start("The Outing"))
            state.began()
            assertEquals(exit, 2, taken[0])
            state.stop()
            assertEquals(exit, 2, released[0])
        }
    }

    @Test
    fun no_hold_is_taken_before_a_start_or_by_a_download() {
        val (state, taken, _) = exportWithHold()
        state.began()
        assertEquals("a service beginning with no export running holds nothing", 0, taken[0])
        val download = BackgroundWorkState(BackgroundWorkKind.DOWNLOAD)
        var downloadTaken = 0
        download.hold = WakeHold({ downloadTaken++ }, {})
        download.start("VoxCPM2 2B")
        download.began()
        assertEquals("a download waits on the network and keeps no CPU awake", 0, downloadTaken)
        assertTrue(BackgroundWorkKind.EXPORT.keepsCpuAwake)
        assertFalse(BackgroundWorkKind.DOWNLOAD.keepsCpuAwake)
    }

    @Test
    fun the_daily_limit_pauses_a_running_export_and_ends_a_download() {
        val (export, _, released) = exportWithHold()
        assertFalse("nothing running, nothing to pause", export.timedOut())
        export.start("The Outing")
        export.began()
        assertTrue("a running export is paused and the reader told", export.timedOut())
        assertFalse(export.accepts())
        assertEquals(1, released[0])
        assertTrue("the reader's Continue starts it again", export.start("The Outing"))
        val download = BackgroundWorkState(BackgroundWorkKind.DOWNLOAD)
        download.start("VoxCPM2 2B")
        assertFalse("a download ends at the limit as before", download.timedOut())
        assertFalse(download.accepts())
        assertEquals(
            "the paused notice never replaces the running one",
            BackgroundWorkKind.EXPORT.notificationId + 1,
            BackgroundWorkKind.EXPORT.pausedNotificationId,
        )
        assertTrue(BackgroundWorkKind.entries.map { it.pausedNotificationId }
            .none { id -> BackgroundWorkKind.entries.any { it.notificationId == id } })
    }
}
