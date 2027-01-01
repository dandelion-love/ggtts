package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri

/**
 * Android no longer lets the app open the folder it saved. Uninstalling the app ends a grant, and a backup brings the
 * saved folder back without it. The files are untouched, so this is told apart from files that are missing (#1485).
 */
internal class SharedFolderAccessLost : IllegalStateException("Persistent folder access is unavailable")

internal fun ContentResolver.requireFolderAccess(tree: Uri, write: Boolean = false) {
    if (persistedUriPermissions.none { it.uri == tree && it.isReadPermission && (!write || it.isWritePermission) }) {
        throw SharedFolderAccessLost()
    }
}

/** The channel's error code for a failed operation on the shared folder. */
internal fun sharedStorageErrorCode(error: Throwable): String =
    if (generateSequence(error) { it.cause }.take(8).any { it is SharedFolderAccessLost }) "folder_access"
    else "shared_storage"
