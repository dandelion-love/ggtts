package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class DeviceRoomTest {
    private val storage = "com.android.externalstorage.documents"

    @Test fun names_the_volume_of_a_storage_provider_document() {
        assertEquals("primary", DeviceRoom.volumeOf(storage, "primary:Models/ggtts"))
        assertEquals("primary", DeviceRoom.volumeOf(storage, "primary:"))
        assertEquals("1A2B-3C4D", DeviceRoom.volumeOf(storage, "1A2B-3C4D:ggtts"))
    }

    @Test fun any_other_provider_or_shape_has_no_volume() {
        assertNull(DeviceRoom.volumeOf("com.android.providers.downloads.documents", "primary:Models"))
        assertNull(DeviceRoom.volumeOf(null, "primary:Models"))
        assertNull(DeviceRoom.volumeOf(storage, null))
        assertNull(DeviceRoom.volumeOf(storage, "Models"))
        assertNull(DeviceRoom.volumeOf(storage, ":Models"))
    }
}
