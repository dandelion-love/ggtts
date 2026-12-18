package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class SharedModelDiscoveryTest {
    private val hash = "a".repeat(64)
    private val generated = "ggtts-aaaaaaaaaaaa-88da2920-552a-42e8-aef3-c4340ea4a870-model.gguf"

    @Test fun verifiesFullPinBeforeAcceptingAnAppFile() {
        val checked = mutableListOf<String>()
        val candidates = sequenceOf(
            ModelCandidate("temporary", ".ggtts-token.part", 4),
            ModelCandidate("other", generated.replace("aaaaaaaaaaaa", "aaaaaaaaaaab"), 4),
            ModelCandidate("partial", "model.gguf", 3),
            ModelCandidate("corrupt", "model.gguf", 4),
            ModelCandidate("valid", generated, null),
        )
        assertEquals("valid", verifiedCandidate(candidates, "model.gguf", 4, hash) {
            checked.add(it)
            if (it == "corrupt") throw ModelPinMismatch()
        })
        assertEquals(listOf("corrupt", "valid"), checked)
    }

    @Test fun acceptsOriginalNameAndRejectsUnverifiedFiles() {
        val docs = sequenceOf(ModelCandidate("original", "model.gguf", 4))
        assertEquals("original", verifiedCandidate(docs, "model.gguf", 4, hash) {})
        assertNull(verifiedCandidate(docs, "model.gguf", 4, hash) { throw ModelPinMismatch() })
        assertThrows(SecurityException::class.java) {
            verifiedCandidate(docs, "model.gguf", 4, hash) { throw SecurityException() }
        }
    }
}
