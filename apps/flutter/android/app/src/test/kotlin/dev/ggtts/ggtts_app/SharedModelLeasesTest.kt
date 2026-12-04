package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class SharedModelLeasesTest {
    private class Descriptor(override val fd: Int) : SharedModelDescriptor {
        var closed = false
        var failClose = false
        override fun close() { check(!closed); if (failClose) error("close failed"); closed = true }
    }
    private fun spec(role: String) = SharedModelReadSpec(role, "content://provider/$role", 10, "a".repeat(64))
    private fun expectFailure(block: () -> Unit) {
        try { block(); fail("expected failure") } catch (_: IllegalStateException) {} catch (_: IllegalArgumentException) {}
    }

    @Test fun descriptors_remain_open_until_the_lease_is_released() {
        val opened = mutableListOf<Descriptor>()
        val leases = SharedModelLeases { _, _ -> Descriptor(20 + opened.size).also(opened::add) }
        val lease = leases.open("tree", listOf(spec("model"), spec("codec")))
        assertEquals("/proc/self/fd/20", lease.paths["model"])
        assertEquals("/proc/self/fd/21", lease.paths["codec"])
        assertTrue(opened.none { it.closed })
        expectFailure { leases.open("tree", listOf(spec("model"))) }
        expectFailure { leases.release("wrong") }
        leases.release(lease.token)
        assertTrue(opened.all { it.closed })
        expectFailure { leases.release(lease.token) }
    }

    @Test fun a_failed_second_open_closes_the_first_descriptor() {
        val opened = Descriptor(20)
        val leases = SharedModelLeases { _, file ->
            if (file.role == "codec") error("permission revoked") else opened
        }
        expectFailure { leases.open("tree", listOf(spec("model"), spec("codec"))) }
        assertTrue(opened.closed)
    }

    @Test fun invalid_specs_are_refused_before_opening_anything() {
        var count = 0
        val leases = SharedModelLeases { _, _ -> count++; Descriptor(20) }
        expectFailure { leases.open("tree", emptyList()) }
        expectFailure { leases.open("tree", listOf(spec("model"), spec("model"))) }
        expectFailure { leases.open("tree", listOf(spec("other"))) }
        expectFailure { leases.open("tree", listOf(spec("model").copy(sha256 = "bad"))) }
        assertEquals(0, count)
    }

    @Test fun the_codecs_litert_export_is_leased_beside_the_release_files() {
        val opened = mutableListOf<Descriptor>()
        val leases = SharedModelLeases { _, _ -> Descriptor(20 + opened.size).also(opened::add) }
        val roles = listOf("model", "codec", "codec_litert", "voice")
        val lease = leases.open("tree", roles.map(::spec))
        assertEquals("/proc/self/fd/22", lease.paths["codec_litert"])
        leases.release(lease.token)
        expectFailure { leases.open("tree", (roles + "other").map(::spec)) }
        assertEquals(4, opened.size)
    }

    @Test fun close_releases_the_active_lease_and_prevents_reuse() {
        val doc = Descriptor(20)
        val leases = SharedModelLeases { _, _ -> doc }
        leases.open("tree", listOf(spec("model")))
        leases.close()
        assertTrue(doc.closed)
        expectFailure { leases.open("tree", listOf(spec("model"))) }
    }

    @Test fun failed_descriptor_cleanup_fences_future_leases() {
        val doc = Descriptor(20).also { it.failClose = true }
        val leases = SharedModelLeases { _, _ -> doc }
        val lease = leases.open("tree", listOf(spec("model")))
        expectFailure { leases.release(lease.token) }
        expectFailure { leases.open("tree", listOf(spec("model"))) }
    }

    @Test fun unclaimed_lease_is_cleaned_up_when_its_channel_closes() {
        val doc = Descriptor(20)
        val registry = SharedModelLeases { _, _ -> doc }
        val channel = SharedModelLeaseHandoff(registry)
        val lease = channel.open("tree", listOf(spec("model")))
        channel.close()
        assertTrue(doc.closed)
        expectFailure { channel.claim(lease.token) }
    }

    @Test fun claimed_lease_survives_channel_close_until_explicit_release() {
        val doc = Descriptor(20)
        val registry = SharedModelLeases { _, _ -> doc }
        val original = SharedModelLeaseHandoff(registry)
        val lease = original.open("tree", listOf(spec("model")))
        original.claim(lease.token)
        original.close()
        assertFalse(doc.closed)
        val replacementChannel = SharedModelLeaseHandoff(registry)
        replacementChannel.release(lease.token)
        assertTrue(doc.closed)
    }
}
