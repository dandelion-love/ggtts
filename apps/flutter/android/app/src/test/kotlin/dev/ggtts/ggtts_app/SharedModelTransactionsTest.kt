package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.security.MessageDigest

class SharedModelTransactionsTest {
    private class Document : PendingSharedModel {
        val bytes = ByteArrayOutputStream()
        var published = false
        var discarded = false
        var failWrite = false
        var failDiscard = false
        var corruptStored = false
        var seekable = true
        override fun write(bytes: ByteArray) {
            if (failWrite) throw IllegalStateException("write failed")
            this.bytes.write(bytes)
        }
        override fun publish(name: String): String {
            check(name.startsWith("ggtts-"))
            published = true
            return "content://test/$name"
        }
        override fun verify(size: Long, sha256: String): Boolean {
            val data = bytes.toByteArray()
            val actual = MessageDigest.getInstance("SHA-256").digest(data)
                .joinToString("") { "%02x".format(it.toInt() and 0xff) }
            return seekable && !corruptStored && data.size.toLong() == size && actual == sha256
        }
        override fun discard() {
            if (failDiscard) throw IllegalStateException("discard failed")
            discarded = true
        }
    }
    private fun digest(bytes: ByteArray) = MessageDigest.getInstance("SHA-256")
        .digest(bytes).joinToString("") { "%02x".format(it.toInt() and 0xff) }
    private fun expectFailure(block: () -> Unit) {
        try { block(); fail("expected failure") } catch (_: IllegalArgumentException) {} catch (_: IllegalStateException) {}
    }

    @Test fun publishes_only_the_exact_pinned_bytes() {
        val docs = mutableListOf<Document>()
        val tx = SharedModelTransactions { _, _ -> Document().also(docs::add) }
        val bytes = "model contents".toByteArray()
        val id = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes))
        tx.write(id, bytes.copyOfRange(0, 3))
        tx.write(id, bytes.copyOfRange(3, bytes.size))
        assertTrue(tx.commit(id).startsWith("content://test/ggtts-"))
        assertArrayEquals(bytes, docs.single().bytes.toByteArray())
        assertTrue(docs.single().published)
        expectFailure { tx.abort(id) }
    }

    @Test fun short_corrupt_oversized_or_failed_writes_never_publish() {
        val bytes = "model contents".toByteArray()
        for (scenario in listOf("short", "corrupt", "oversized", "write")) {
            val doc = Document()
            val tx = SharedModelTransactions { _, _ -> doc }
            val id = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes))
            when (scenario) {
                "short" -> tx.write(id, bytes.copyOfRange(0, 3))
                "corrupt" -> tx.write(id, ByteArray(bytes.size))
                "oversized" -> expectFailure { tx.write(id, bytes + 0) }
                "write" -> { doc.failWrite = true; expectFailure { tx.write(id, bytes) } }
            }
            expectFailure { tx.commit(id) }
            assertFalse(doc.published)
            tx.abort(id)
            assertTrue(doc.discarded)
        }
    }

    @Test fun failed_cleanup_can_be_retried_and_close_discards_pending() {
        val docs = mutableListOf<Document>()
        val tx = SharedModelTransactions { _, _ -> Document().also(docs::add) }
        val bytes = "x".toByteArray()
        val first = tx.begin("tree", "a.gguf", 1, digest(bytes))
        docs[0].failDiscard = true
        expectFailure { tx.abort(first) }
        docs[0].failDiscard = false
        tx.abort(first)
        tx.begin("tree", "b.gguf", 1, digest(bytes))
        tx.close()
        assertTrue(docs.all { it.discarded })
        expectFailure { tx.begin("tree", "c.gguf", 1, digest(bytes)) }
    }

    @Test fun provider_corruption_is_caught_by_readback_before_publication() {
        val doc = Document().also { it.corruptStored = true }
        val tx = SharedModelTransactions { _, _ -> doc }
        val bytes = "model contents".toByteArray()
        val id = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes))
        tx.write(id, bytes)
        expectFailure { tx.commit(id) }
        assertFalse(doc.published)
        tx.abort(id)
        assertTrue(doc.discarded)
    }

    @Test fun non_seekable_provider_output_is_not_published() {
        val doc = Document().also { it.seekable = false }
        val tx = SharedModelTransactions { _, _ -> doc }
        val bytes = "model contents".toByteArray()
        val id = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes))
        tx.write(id, bytes)
        expectFailure { tx.commit(id) }
        assertFalse(doc.published)
        tx.abort(id)
        assertTrue(doc.discarded)
    }

    @Test fun refuses_unsafe_names_and_invalid_pins_before_creating_a_document() {
        var creates = 0
        val tx = SharedModelTransactions { _, _ -> creates++; Document() }
        expectFailure { tx.begin("tree", "../model.gguf", 1, "a".repeat(64)) }
        expectFailure { tx.begin("tree", "model.gguf", 0, "a".repeat(64)) }
        expectFailure { tx.begin("tree", "model.gguf", 1, "bad") }
        assertEquals(0, creates)
    }
}
