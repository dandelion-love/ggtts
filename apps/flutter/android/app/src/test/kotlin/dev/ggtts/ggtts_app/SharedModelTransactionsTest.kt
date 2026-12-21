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

    /** A folder of named temporary documents that outlive a transfer, as a document provider's do. */
    private class Folder : SharedModelBackend {
        val docs = mutableMapOf<String, Document>()
        var kept = mutableMapOf<String, Boolean>()
        override fun create(tree: String, temporaryName: String): PendingSharedModel =
            Document().also { docs[temporaryName] = it }.let { doc -> tracked(temporaryName, doc, 0) }
        override fun resume(tree: String, temporaryName: String): PendingSharedModel? {
            val doc = docs[temporaryName] ?: return null
            return tracked(temporaryName, doc, doc.bytes.size().toLong())
        }
        val undeletable = mutableSetOf<String>()
        override fun keptPartials(tree: String) = docs.keys.toList()
        override fun deletePartial(tree: String, name: String) {
            check(name !in undeletable) { "delete failed" }
            docs.remove(name)
        }
        private fun tracked(name: String, doc: Document, from: Long) = object : PendingSharedModel by doc {
            override val kept: Long = from
            override fun keep() { this@Folder.kept[name] = true }
            override fun discard() { doc.discard(); docs.remove(name) }
        }
    }

    @Test fun an_interrupted_transfer_keeps_its_bytes_and_the_next_continues_from_them() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val bytes = "model contents for a resumed transfer".toByteArray()
        val pin = digest(bytes)
        val first = tx.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        assertEquals(0L, first.kept)
        tx.write(first.token, bytes.copyOfRange(0, 10))
        tx.abort(first.token, keep = true)
        assertEquals(setOf(resumableName(bytes.size.toLong(), pin)), folder.docs.keys)

        val second = tx.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        assertEquals(10L, second.kept)
        tx.write(second.token, bytes.copyOfRange(10, bytes.size))
        assertTrue(tx.commit(second.token).startsWith("content://test/ggtts-"))
        assertArrayEquals(bytes, folder.docs.values.single().bytes.toByteArray())
    }

    @Test fun a_second_writer_for_the_same_model_is_refused_while_the_first_runs() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val bytes = "model contents".toByteArray()
        val first = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true)
        tx.write(first.token, bytes.copyOfRange(0, 4))
        expectFailure { tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true) }
        // The first writer's bytes are untouched by the refused second.
        tx.write(first.token, bytes.copyOfRange(4, bytes.size))
        tx.commit(first.token)
        assertArrayEquals(bytes, folder.docs.values.single().bytes.toByteArray())
        // Once it has ended, the model can be transferred again.
        tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true)
    }

    @Test fun cancelling_deletes_the_kept_bytes() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val bytes = "model contents".toByteArray()
        val first = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true)
        tx.write(first.token, bytes.copyOfRange(0, 4))
        tx.abort(first.token, keep = true)
        val second = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true)
        assertEquals(4L, second.kept)
        tx.abort(second.token)
        assertTrue(folder.docs.isEmpty())
        assertEquals(0L, tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true).kept)
    }

    @Test fun kept_bytes_from_content_that_has_since_changed_fail_verification_and_are_never_published() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val old = "old model contents!!".toByteArray()
        val new = "new model contents!!".toByteArray()
        val pin = digest(new)
        val first = tx.begin("tree", "model.gguf", new.size.toLong(), pin, resumable = true)
        tx.write(first.token, old.copyOfRange(0, 8))
        tx.abort(first.token, keep = true)
        val second = tx.begin("tree", "model.gguf", new.size.toLong(), pin, resumable = true)
        tx.write(second.token, new.copyOfRange(8, new.size))
        expectFailure { tx.commit(second.token) }
        assertFalse(folder.docs.values.single().published)
        // A failed transfer is never kept: the next starts from zero.
        tx.abort(second.token, keep = true)
        assertEquals(0L, tx.begin("tree", "model.gguf", new.size.toLong(), pin, resumable = true).kept)
    }

    private fun keptPartial(folder: Folder, tx: SharedModelTransactions, bytes: ByteArray, upTo: Int): String {
        val begun = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true)
        tx.write(begun.token, bytes.copyOfRange(0, upTo))
        tx.abort(begun.token, keep = true)
        return resumableName(bytes.size.toLong(), digest(bytes))
    }

    @Test fun retiring_deletes_only_partials_no_offered_model_still_uses() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val wanted = "a model still offered".toByteArray()
        val dropped = "a model the catalog dropped".toByteArray()
        val keep = keptPartial(folder, tx, wanted, 5)
        val stale = keptPartial(folder, tx, dropped, 5)
        // Other documents in the user's folder are never touched, whatever they are named.
        for (other in listOf("model.gguf", ".ggtts-1234.part", "ggtts-abc-model.gguf", ".ggtts-${"0".repeat(16)}-x.part")) {
            folder.docs[other] = Document()
        }
        val retired = tx.retire("tree", listOf(wanted.size.toLong() to digest(wanted)))
        assertEquals(listOf(stale), retired.deleted)
        assertTrue(retired.failed.isEmpty())
        assertTrue(keep in folder.docs)
        assertFalse(stale in folder.docs)
        assertEquals(5, folder.docs.size)
        // The kept one still resumes.
        assertEquals(5L, tx.begin("tree", "model.gguf", wanted.size.toLong(), digest(wanted), resumable = true).kept)
    }

    @Test fun retiring_never_deletes_a_partial_a_running_transfer_is_writing() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val bytes = "a model being downloaded now".toByteArray()
        val running = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes), resumable = true)
        tx.write(running.token, bytes.copyOfRange(0, 4))
        val retired = tx.retire("tree", emptyList())
        assertTrue(retired.deleted.isEmpty())
        tx.write(running.token, bytes.copyOfRange(4, bytes.size))
        tx.commit(running.token)
    }

    @Test fun a_partial_that_cannot_be_deleted_is_reported_and_the_rest_still_go() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val first = keptPartial(folder, tx, "first dropped model".toByteArray(), 3)
        val second = keptPartial(folder, tx, "second dropped model".toByteArray(), 3)
        folder.undeletable += first
        val retired = tx.retire("tree", emptyList())
        assertEquals(listOf(first), retired.failed)
        assertEquals(listOf(second), retired.deleted)
        assertEquals(setOf(first), folder.docs.keys)
    }

    /**
     * Android 15's external storage provider as a Galaxy Z Fold3 showed it (#1339): its listing leaves out
     * dot-files, it refuses to delete them, and a create of a name that already exists fails ("Failed to touch").
     */
    private class HidingFolder : SharedModelBackend {
        val docs = mutableMapOf<String, Document>()
        var undeletable: (String) -> Boolean = { it.startsWith(".") }
        override fun create(tree: String, temporaryName: String): PendingSharedModel {
            check(temporaryName !in docs) { "Failed to touch $temporaryName" }
            val doc = Document().also { docs[temporaryName] = it }
            return tracked(temporaryName, doc, 0)
        }
        override fun resume(tree: String, temporaryName: String): PendingSharedModel? {
            if (temporaryName.startsWith(".")) return null
            val doc = docs[temporaryName] ?: return null
            return tracked(temporaryName, doc, doc.bytes.size().toLong())
        }
        override fun keptPartials(tree: String) = docs.keys.filterNot { it.startsWith(".") }
        override fun deletePartial(tree: String, name: String) {
            check(!undeletable(name)) { "Failed to delete $name" }
            docs.remove(name)
        }
        private fun tracked(name: String, doc: Document, from: Long) = object : PendingSharedModel by doc {
            override val kept: Long = from
            override fun keep() {}
            override fun discard() {
                check(!undeletable(name)) { "Failed to delete $name" }
                docs.remove(name)
            }
        }
    }

    @Test fun stop_whose_cleanup_fails_does_not_block_every_later_download_into_the_folder() {
        val folder = HidingFolder()
        val tx = SharedModelTransactions(folder)
        val bytes = "a model stopped part way through".toByteArray()
        val pin = digest(bytes)
        val first = tx.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        tx.write(first.token, bytes.copyOfRange(0, 6))
        // Stop: the provider refuses to delete the partial, so the cleanup fails and the bytes stay.
        folder.undeletable = { true }
        expectFailure { tx.abort(first.token) }
        tx.abort(first.token, keep = true)
        // The next Prepare, here and after a restart, finds the partial and continues from it.
        for (process in listOf(tx, SharedModelTransactions(folder))) {
            val next = process.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
            assertEquals(6L, next.kept)
            process.abort(next.token, keep = true)
        }
        val last = SharedModelTransactions(folder)
        val next = last.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        last.write(next.token, bytes.copyOfRange(6, bytes.size))
        assertTrue(last.commit(next.token).startsWith("content://test/ggtts-"))
    }

    @Test fun a_leftover_the_folder_hides_and_will_not_delete_gets_a_fresh_name_not_a_failure() {
        val folder = HidingFolder()
        val bytes = "a model whose usual partial name is taken".toByteArray()
        val pin = digest(bytes)
        // Left by a build that named partials with a leading dot, or by a provider that hides this name too.
        folder.docs[".ggtts-${pin.take(16)}-${bytes.size}.part"] = Document()
        folder.docs[resumableName(bytes.size.toLong(), pin)] = Document()
        folder.undeletable = { true }
        val tx = SharedModelTransactions(folder)
        val begun = tx.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        assertEquals(0L, begun.kept)
        tx.write(begun.token, bytes)
        assertTrue(tx.commit(begun.token).startsWith("content://test/ggtts-"))
    }

    @Test fun retire_keeps_any_name_of_a_wanted_pin_and_deletes_the_old_dot_name_of_a_dropped_one() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val wanted = "a model still offered".toByteArray()
        val dropped = "a model the catalog dropped".toByteArray()
        val fallback = "ggtts-${digest(wanted).take(16)}-${wanted.size}-0123abcd.part"
        val oldDot = ".ggtts-${digest(dropped).take(16)}-${dropped.size}.part"
        folder.docs[fallback] = Document()
        folder.docs[oldDot] = Document()
        val retired = tx.retire("tree", listOf(wanted.size.toLong() to digest(wanted)))
        assertEquals(listOf(oldDot), retired.deleted)
        assertEquals(setOf(fallback), folder.docs.keys)
    }

    @Test fun a_one_off_transfer_temporary_has_no_leading_dot_so_a_hiding_folder_still_lists_it() {
        val folder = HidingFolder()
        val tx = SharedModelTransactions(folder)
        val bytes = "a one-off transfer".toByteArray()
        val token = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes))
        val name = folder.docs.keys.single()
        assertFalse(name.startsWith("."))
        assertTrue(isSingleUseTemporary(name))
        assertEquals(listOf(name), folder.keptPartials("tree"))
        tx.abort(token)
    }

    @Test fun retire_deletes_leftover_one_off_temporaries_but_never_one_being_written() {
        val folder = Folder()
        val tx = SharedModelTransactions(folder)
        val bytes = "a one-off transfer still running".toByteArray()
        val running = tx.begin("tree", "model.gguf", bytes.size.toLong(), digest(bytes))
        val writing = folder.docs.keys.single()
        val leftover = "ggtts-0123abcd-0123-4567-89ab-0123456789ab.part"
        val oldDot = ".ggtts-fedcba98-7654-3210-fedc-ba9876543210.part"
        val unrelated = listOf("ggtts-not-a-uuid.part", ".ggtts-1234.part", "model.gguf")
        for (name in listOf(leftover, oldDot) + unrelated) folder.docs[name] = Document()
        val retired = tx.retire("tree", emptyList())
        assertEquals(setOf(leftover, oldDot), retired.deleted.toSet())
        assertEquals(setOf(writing) + unrelated, folder.docs.keys)
        tx.write(running, bytes)
        tx.commit(running)
    }

    /** A provider whose delete throws although the document is gone, as Android 15's did on Stop (#1339). */
    private class VanishingFolder : SharedModelBackend {
        val docs = mutableMapOf<String, Document>()
        override fun create(tree: String, temporaryName: String): PendingSharedModel {
            check(temporaryName !in docs) { "Failed to touch $temporaryName" }
            val doc = Document().also { docs[temporaryName] = it }
            return object : PendingSharedModel by doc {
                override fun keep() {}
                override fun discard() {
                    docs.remove(temporaryName)
                    throw IllegalStateException("Failed to delete $temporaryName")
                }
            }
        }
        override fun keptPartials(tree: String) = docs.keys.toList()
    }

    @Test fun a_stop_whose_cleanup_throws_never_refuses_the_next_download_in_the_same_process() {
        val folder = VanishingFolder()
        val tx = SharedModelTransactions(folder)
        val bytes = "a model stopped part way through".toByteArray()
        val pin = digest(bytes)
        val first = tx.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        tx.write(first.token, bytes.copyOfRange(0, 6))
        // Stop: the delete throws, and nothing retries it.
        expectFailure { tx.abort(first.token) }
        assertTrue(folder.docs.isEmpty())
        // Download again, in the same process.
        val next = tx.begin("tree", "model.gguf", bytes.size.toLong(), pin, resumable = true)
        assertEquals(0L, next.kept)
        tx.write(next.token, bytes)
        assertTrue(tx.commit(next.token).startsWith("content://test/ggtts-"))
        tx.close()
    }

    @Test fun a_failed_cleanup_is_still_retried_by_close() {
        val docs = mutableListOf<Document>()
        val tx = SharedModelTransactions { _, _ -> Document().also(docs::add) }
        val bytes = "x".toByteArray()
        val first = tx.begin("tree", "a.gguf", 1, digest(bytes), resumable = true)
        docs[0].failDiscard = true
        expectFailure { tx.abort(first.token) }
        docs[0].failDiscard = false
        tx.close()
        assertTrue(docs[0].discarded)
    }
}
