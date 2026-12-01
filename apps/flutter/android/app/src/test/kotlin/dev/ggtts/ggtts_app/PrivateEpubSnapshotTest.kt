package dev.ggtts.ggtts_app

import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class PrivateEpubSnapshotTest {
    @Test fun boundedCopyUsesUniqueOwnedPathsAndRefusesUnownedRelease() {
        val root = Files.createTempDirectory("epub-snapshot").toFile()
        try {
            val a = PrivateEpubSnapshot.copy(root, ByteArrayInputStream("first".toByteArray()), limit = 5)
            val b = PrivateEpubSnapshot.copy(root, ByteArrayInputStream("second".toByteArray()), limit = 6)
            assertNotEquals(a.parent, b.parent)
            assertEquals("first", a.readText())
            assertFalse(PrivateEpubSnapshot.release(root, "../other"))
            assertTrue(PrivateEpubSnapshot.release(root, a.parentFile.name))
            assertTrue(b.exists())
        } finally { root.deleteRecursively() }
    }

    @Test fun oversizedUnknownLengthFailureAndCancellationRemovePartial() {
        val root = Files.createTempDirectory("epub-snapshot").toFile()
        try {
            val broken = object : InputStream() {
                var reads = 0
                override fun read(): Int = throw UnsupportedOperationException()
                override fun read(b: ByteArray, o: Int, n: Int): Int {
                    if (reads++ > 0) throw IOException("provider failed")
                    b[o] = 1; return 1
                }
            }
            assertThrows(Exception::class.java) { PrivateEpubSnapshot.copy(root, ByteArrayInputStream(ByteArray(6)), limit = 5) }
            assertThrows(IOException::class.java) { PrivateEpubSnapshot.copy(root, broken) }
            var checks = 0
            assertThrows(IllegalStateException::class.java) {
                PrivateEpubSnapshot.copy(root, ByteArrayInputStream(ByteArray(10)), cancelled = { ++checks > 1 })
            }
            assertTrue(root.listFiles()!!.isEmpty())
        } finally { root.deleteRecursively() }
    }
    @Test fun restartRecoveryRunsOnlyOnceAndDoesNotDeleteActiveSnapshots() {
        val root = Files.createTempDirectory("epub-recovery").toFile()
        try {
            val previous = PrivateEpubSnapshot.copy(root, ByteArrayInputStream("old".toByteArray()))
            val unrelated = java.io.File(root, "user-file").apply { writeText("keep") }
            val session = EpubSnapshotSession()
            session.prepare(root)
            assertFalse(previous.exists())
            assertTrue(unrelated.exists())
            val active = PrivateEpubSnapshot.copy(root, ByteArrayInputStream("new".toByteArray()))
            session.prepare(root)
            assertTrue(active.exists())
        } finally { root.deleteRecursively() }
    }

    @Test fun cancelledPickerRemainsReservedUntilItsActivityResult() {
        val gate = EpubRequestGate()
        assertTrue(gate.begin())
        // Cancellation does not call finish; a late Activity result still belongs
        // to this request and must not be routed into a new selection.
        assertFalse(gate.begin())
        gate.finish()
        assertTrue(gate.begin())
    }

    @Test fun recoveryAndReleaseDoNotFollowSnapshotDirectorySymlink() {
        val root = Files.createTempDirectory("epub-symlink").toFile()
        val outside = Files.createTempDirectory("epub-target").toFile()
        try {
            val original = java.io.File(outside, "book.epub").apply { writeText("keep") }
            val handle = "12345678-1234-1234-1234-123456789abc"
            try { Files.createSymbolicLink(root.toPath().resolve(handle), outside.toPath()) }
            catch (error: Exception) { org.junit.Assume.assumeNoException(error) }
            assertFalse(PrivateEpubSnapshot.release(root, handle))
            EpubSnapshotSession().prepare(root)
            assertTrue(original.exists())
        } finally { root.deleteRecursively(); outside.deleteRecursively() }
    }

}
