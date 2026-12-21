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
        assertTrue(state.stop())
    }

    @Test
    fun the_export_starts_once_updates_while_running_and_stops_once_apart_from_a_download() {
        val download = BackgroundWork.states.getValue(BackgroundWorkKind.DOWNLOAD)
        val export = BackgroundWork.states.getValue(BackgroundWorkKind.EXPORT)
        assertTrue("the export starts its own service", export.start("The Outing"))
        assertFalse("a download is not started by an export", download.accepts())
        assertTrue("a download beside it starts its own", download.start("VoxCPM2 2B"))
        assertFalse("a second export start only retitles", export.start("The Outing, again"))
        assertTrue(export.accepts())
        assertTrue("the download's stop ends only the download", download.stop())
        assertTrue("the export still takes progress", export.accepts())
        export.ended()
        assertFalse("an export ended by Android takes no progress", export.accepts())
        assertTrue("the next export starts it again", export.start("The Outing"))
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
            2, BackgroundWorkKind.entries.map { it.notificationId }.toSet().size)
        assertEquals(2, BackgroundWorkKind.entries.map { it.channelId }.toSet().size)
        assertEquals(ModelDownloadService.NAME, BackgroundWorkKind.DOWNLOAD.channel)
        assertEquals(AudiobookExportService.NAME, BackgroundWorkKind.EXPORT.channel)
    }
}
