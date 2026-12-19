package ggtts.demo

import org.json.JSONObject

/** The engines the library registers, read from its options schema (`Ggtts.optionsSchema`). */
object EngineList {
    fun modelEngines(schema: String): List<String> {
        val models = JSONObject(schema)
            .getJSONObject("properties")
            .getJSONObject("load")
            .getJSONObject("properties")
            .getJSONObject("engine")
            .getJSONObject("x-ggtts-engines")
            .getJSONArray("model")
        return List(models.length()) { models.getString(it) }
    }
}
