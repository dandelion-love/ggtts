package ggtts.demo

import java.io.File
import org.json.JSONObject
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
        assertEquals(listOf("qwen3-tts", "kitten-tts-2", "voxcpm"), EngineList.modelEngines(schema))
    }

    @Test
    fun anEngineAddedToTheSchemaIsListed() {
        val grown = JSONObject(schema)
        grown.getJSONObject("properties").getJSONObject("load").getJSONObject("properties")
            .getJSONObject("engine").getJSONObject("x-ggtts-engines").getJSONArray("model").put("another")
        assertEquals(EngineList.modelEngines(schema) + "another", EngineList.modelEngines(grown.toString()))
    }

    @Test
    fun ignoresOtherModelListsAndScriptedEngines() {
        val registry = """{"files":{"model":["unrelated"]},"scripted":["fake"],"model":["second","first"]}"""
        val text = """{"properties":{"load":{"properties":{"engine":{"x-ggtts-engines":$registry}}}}}"""
        assertEquals(listOf("second", "first"), EngineList.modelEngines(text))
    }
}
