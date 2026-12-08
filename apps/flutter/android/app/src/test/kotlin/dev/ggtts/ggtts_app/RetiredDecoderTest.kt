package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class RetiredDecoderTest {
    private val name = "ggtts-ad3573703b39-00000000-0000-4000-8000-000000000919-qwen-codec-12hz-litert-w64-192-fp16-gpufix1.tflite"
    private val hash = "ad3573703b3985831b7b0153450296af0aebd7038b09bd309370b98e1312b2d4"
    @Test fun onlyAppNamedDecoderIsEligible() {
        assertTrue(isRetiredDecoderName(name))
        assertFalse(isRetiredDecoderName("manual.tflite"))
        assertFalse(isRetiredDecoderName("other-$name"))
    }
    @Test fun sizeAndDigestMustBothMatch() {
        assertTrue(isRetiredDecoderContent(232413728L, hash))
        assertFalse(isRetiredDecoderContent(1L, hash))
        assertFalse(isRetiredDecoderContent(232413728L, "0".repeat(64)))
    }
}
