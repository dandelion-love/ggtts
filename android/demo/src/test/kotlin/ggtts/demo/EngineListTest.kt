package ggtts.demo

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test

/** The demo's engine picker is the library's registry, read from its options schema. */
class EngineListTest {
    private val schema = generateSequence(File("").absoluteFile) { it.parentFile }
        .map { File(it, "schemas/ggtts-options-1.schema.json") }
        .first { it.isFile }
        .readText()

    @Test
    fun theModelEnginesAreTheSchemas() {
        assertEquals(listOf("qwen3-tts", "kitten-tts-2"), EngineList.modelEngines(schema))
    }

    @Test
    fun anEngineAddedToTheSchemaIsListed() {
        val grown = schema.replace("\"kitten-tts-2\"\n            ]", "\"kitten-tts-2\",\n              \"another\"\n            ]")
        assertEquals(listOf("qwen3-tts", "kitten-tts-2", "another"), EngineList.modelEngines(grown))
    }
}
