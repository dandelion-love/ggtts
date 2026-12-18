package ggtts.demo

/** The engines the library registers, read from its options schema (`Ggtts.optionsSchema`). */
object EngineList {
    /** The `model` list of `x-ggtts-engines` in the schema text. The schema is the library's own, so its shape is fixed. */
    fun modelEngines(schema: String): List<String> {
        val list = Regex("\"x-ggtts-engines\"\\s*:\\s*\\{\\s*\"model\"\\s*:\\s*\\[([^\\]]*)]").find(schema)
            ?: error("the options schema lists no engines (x-ggtts-engines)")
        return Regex("\"([^\"]+)\"").findAll(list.groupValues[1]).map { it.groupValues[1] }.toList()
    }
}
