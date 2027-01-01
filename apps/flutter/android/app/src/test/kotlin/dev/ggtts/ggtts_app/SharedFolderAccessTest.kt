package dev.ggtts.ggtts_app

import org.junit.Assert.assertEquals
import org.junit.Test

class SharedFolderAccessTest {
    @Test fun aLostGrantHasItsOwnCodeAlsoAsACause() {
        assertEquals("folder_access", sharedStorageErrorCode(SharedFolderAccessLost()))
        assertEquals("folder_access", sharedStorageErrorCode(RuntimeException("open", SharedFolderAccessLost())))
    }

    @Test fun anyOtherFailureKeepsTheGeneralCode() {
        assertEquals("shared_storage", sharedStorageErrorCode(IllegalStateException("Model is outside the folder")))
        assertEquals("shared_storage", sharedStorageErrorCode(SecurityException()))
    }
}
