package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream

class ReadFilesTest {
    @get:Rule val temporary = TemporaryFolder()

    private class Entry(val fails: Boolean = false) : MusicEntry {
        val bytes = ByteArrayOutputStream()
        var published = false
        var deleted = false
        override val output: OutputStream
            get() = if (fails) object : OutputStream() { override fun write(b: Int) = throw IOException("full") } else bytes
        override fun publish(): String { published = true; return "shown.flac" }
        override fun delete() { deleted = true }
    }

    @Test fun theNameIsTheStartOfTheText() {
        assertEquals("\u4eca\u65e5\u5929\u6c23.flac", ReadFiles.name("\n  \u4eca\u65e5\u5929\u6c23\n\u7b2c\u4e8c\u884c"))
        assertEquals("a feedback.json", ReadFiles.name("a", " feedback.json"))
        assertEquals("a b.flac", ReadFiles.name("a/b"))
        assertEquals("ggtts read.flac", ReadFiles.name("..."))
        assertEquals("ggtts read.flac", ReadFiles.name(""))
        assertEquals("a character is never cut in two", "\ud840\udc00".repeat(40) + ".flac", ReadFiles.name("\ud840\udc00".repeat(50)))
    }

    @Test fun onlyASavedReadsAudioAndFeedbackLeaveTheApp() {
        val reads = temporary.newFolder("reads")
        val audio = File(File(reads, "id").apply { mkdir() }, "audio.flac").apply { writeText("x") }
        val metadata = File(reads, "id/read.json").apply { writeText("{}") }
        val outside = File(temporary.newFolder("other", "id"), "audio.flac").apply { writeText("x") }
        assertEquals(audio.canonicalFile, ReadFiles.owned(reads, audio.path))
        val feedback = File(reads, "id/feedback.json").apply { writeText("{}") }
        assertEquals(feedback.canonicalFile, ReadFiles.owned(reads, feedback.path))
        for (path in listOf(metadata.path, outside.path, "${reads.path}/id/missing.flac", "${reads.path}/../other/id/audio.flac")) {
            assertThrows(path, IllegalArgumentException::class.java) { ReadFiles.owned(reads, path) }
        }
    }

    @Test fun aCopyIsShownWholeOrDeleted() {
        val good = Entry()
        assertEquals("shown.flac", ReadFiles.copy("abc".byteInputStream(), 3, good))
        assertEquals("abc", good.bytes.toString())
        assertTrue(good.published && !good.deleted)
        val short = Entry()
        assertThrows(IllegalStateException::class.java) { ReadFiles.copy("ab".byteInputStream(), 3, short) }
        assertTrue(!short.published && short.deleted)
        val full = Entry(fails = true)
        assertThrows(IOException::class.java) { ReadFiles.copy("abc".byteInputStream(), 3, full) }
        assertTrue(!full.published && full.deleted)
    }
}
