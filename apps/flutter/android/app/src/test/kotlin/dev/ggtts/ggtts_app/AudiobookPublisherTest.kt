package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream

/**
 * A folder that behaves like Android 15's external storage provider for dot-files: it leaves names starting with a
 * dot out of its listing and refuses to create them (#1339). It also renames a colliding create, as providers do.
 */
private class HidingFolder(vararg present: String) : AudiobookFolder {
    val files = linkedMapOf<String, ByteArrayOutputStream>().apply { present.forEach { put(it, ByteArrayOutputStream()) } }
    val created = mutableListOf<String>()

    override fun names(tree: String): Set<String> = files.keys.filterNot { it.startsWith(".") }.toSet()

    override fun create(tree: String, name: String, mime: String): AudiobookDocument {
        if (name.startsWith(".")) throw IllegalStateException("Failed to touch $name")
        var shown = name
        var n = 1
        while (shown in files) shown = name.replace(".", " ($n).").also { n++ }
        val out = ByteArrayOutputStream()
        files[shown] = out
        created += shown
        return object : AudiobookDocument {
            override val name = shown
            override val output = out
            override fun delete() { files.remove(shown) }
        }
    }
}

class AudiobookPublisherTest {
    private fun bytes(n: Int) = ByteArray(n) { (it % 251).toByte() }

    @Test fun copiesTheBookIntoANewDocumentNamedAfterItsTitle() {
        val folder = HidingFolder()
        val book = bytes(3_000_000)
        val name = AudiobookPublisher.publish(folder, "tree", ByteArrayInputStream(book), "The Outing", "m4b")
        assertEquals("The Outing.m4b", name)
        assertArrayEquals(book, folder.files.getValue(name).toByteArray())
    }

    @Test fun aTitleStartingWithADotNeverMakesAHiddenName() {
        val folder = HidingFolder()
        val name = AudiobookPublisher.publish(folder, "tree", ByteArrayInputStream(bytes(10)), "...hidden book", "flac")
        assertEquals("hidden book.flac", name)
        assertTrue(folder.created.none { it.startsWith(".") })
    }

    @Test fun nothingIsReplaced() {
        val folder = HidingFolder("Book.m4b", "Book (2).m4b")
        val name = AudiobookPublisher.publish(folder, "tree", ByteArrayInputStream(bytes(10)), "Book", "m4b")
        assertEquals("Book (3).m4b", name)
        assertEquals(0, folder.files.getValue("Book.m4b").size())
    }

    @Test fun anUnsafeOrEmptyTitleStillNamesAFile() {
        assertEquals("a b c", AudiobookPublisher.stem("a/b:c"))
        assertEquals("Audiobook", AudiobookPublisher.stem(" . . "))
        assertEquals("Audiobook", AudiobookPublisher.stem(""))
        assertEquals(120, AudiobookPublisher.stem("x".repeat(300)).length)
        assertEquals("粵語故事", AudiobookPublisher.stem("粵語故事"))
    }

    @Test fun aFailedCopyLeavesNoPartialFile() {
        val folder = HidingFolder()
        val failing = object : InputStream() {
            var left = 100
            override fun read(): Int = if (left-- > 0) 1 else throw IOException("read failed")
        }
        assertThrows(IOException::class.java) {
            AudiobookPublisher.publish(folder, "tree", failing, "Book", "m4b")
        }
        assertTrue(folder.files.isEmpty())
    }

    @Test fun onlyM4bAndFlacArePublished() {
        assertEquals("audio/mp4", AudiobookPublisher.mime("m4b"))
        assertEquals("audio/flac", AudiobookPublisher.mime("flac"))
        assertThrows(IllegalArgumentException::class.java) {
            AudiobookPublisher.publish(HidingFolder(), "tree", ByteArrayInputStream(bytes(1)), "Book", "wav")
        }
    }
}
