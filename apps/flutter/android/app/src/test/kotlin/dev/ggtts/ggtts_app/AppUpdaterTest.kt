package dev.ggtts.ggtts_app

import android.content.pm.PackageInstaller
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AppUpdaterTest {
    private val apk = ByteArray(200_000) { (it % 251).toByte() }
    private val sha256 = MessageDigest.getInstance("SHA-256").digest(apk).joinToString("") { "%02x".format(it) }

    @Test
    fun only_the_published_app_can_be_updated() {
        assertTrue(AppUpdater.updatable("dev.ggtts.ggtts_app", debuggable = false))
        assertFalse(AppUpdater.updatable("dev.ggtts.ggtts_app", debuggable = true))
        assertFalse(AppUpdater.updatable("dev.ggtts.ggtts_app.uiflows", debuggable = false))
    }

    @Test
    fun the_bytes_android_gets_are_the_bytes_that_were_checked() {
        val copied = ByteArrayOutputStream()
        assertTrue(AppUpdater.copyChecked(apk.inputStream(), copied, apk.size.toLong(), sha256))
        assertArrayEquals(apk, copied.toByteArray())
    }

    @Test
    fun an_altered_short_or_long_file_is_refused() {
        fun copy(bytes: ByteArray) =
            AppUpdater.copyChecked(bytes.inputStream(), ByteArrayOutputStream(), apk.size.toLong(), sha256)
        assertFalse(copy(apk.clone().also { it[100_000] = (it[100_000] + 1).toByte() }))
        assertFalse(copy(apk.copyOf(apk.size - 1)))
        assertFalse(copy(apk + byteArrayOf(0)))
        assertFalse(copy(ByteArray(0)))
    }

    @Test
    fun only_a_file_directly_in_the_update_folder_is_installed() {
        val cache = Files.createTempDirectory("ggtts-update").toFile()
        try {
            assertTrue(AppUpdater.inUpdateFolder(File(cache, "app-update/ggtts-update.apk"), cache))
            assertFalse(AppUpdater.inUpdateFolder(File(cache, "other.apk"), cache))
            assertFalse(AppUpdater.inUpdateFolder(File(cache, "app-update/../other.apk"), cache))
            assertFalse(AppUpdater.inUpdateFolder(File("/sdcard/Download/ggtts-update.apk"), cache))
        } finally {
            cache.deleteRecursively()
        }
    }

    @Test
    fun an_install_that_ends_says_why() {
        assertEquals("cancelled", AppUpdater.end(PackageInstaller.STATUS_FAILURE_ABORTED))
        assertEquals("conflict", AppUpdater.end(PackageInstaller.STATUS_FAILURE_CONFLICT))
        assertEquals("storage", AppUpdater.end(PackageInstaller.STATUS_FAILURE_STORAGE))
        assertEquals("failed", AppUpdater.end(PackageInstaller.STATUS_FAILURE_INVALID))
        assertEquals("failed", AppUpdater.end(PackageInstaller.STATUS_FAILURE_BLOCKED))
    }
}
