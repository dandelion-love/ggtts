package dev.ggtts.ggtts_app

import ggtts.system.ReadGate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SystemEngineChannelTest {
    @Test
    fun a_screen_that_goes_for_good_gives_back_its_turns() {
        val (first, second) = Any() to Any()
        val gate = ReadGate()
        assertTrue(SystemEngineChannel.enter(first, load = true, gate))
        assertTrue(SystemEngineChannel.enter(first, load = false, gate))
        assertTrue(SystemEngineChannel.enter(second, load = false, gate))
        SystemEngineChannel.screenGone(first, gate)
        assertEquals("the other screen still reads", "system=0 reads=1 loads=0", gate.holders)
        SystemEngineChannel.exit(first, load = false, gate)
        assertEquals("a late end takes nobody else's turn", "system=0 reads=1 loads=0", gate.holders)
        SystemEngineChannel.exit(second, load = false, gate)
        assertFalse(gate.busy)
    }
}
