package dev.ggtts.ggtts_app

import java.io.File
import java.io.InputStream
import java.util.UUID

/** Owns only snapshots it creates; provider metadata and filenames are untrusted. */
internal object PrivateEpubSnapshot {
    const val MAX_BYTES = 32L * 1024 * 1024

    fun copy(root: File, input: InputStream, cancelled: () -> Boolean = { false }, limit: Long = MAX_BYTES): File =
        input.use { source ->
            require(limit > 0)
            check(root.isDirectory || root.mkdirs()) { "Cannot create snapshot directory" }
            val dir = File(root, UUID.randomUUID().toString())
            check(dir.mkdir()) { "Cannot reserve snapshot directory" }
            val partial = File(dir, "incoming.part")
            val target = File(dir, "book.epub")
            var complete = false
            try {
                partial.outputStream().use { out ->
                    val buffer = ByteArray(64 * 1024)
                    var total = 0L
                    while (true) {
                        check(!cancelled()) { "Import cancelled" }
                        val n = source.read(buffer)
                        if (n < 0) break
                        check(n > 0) { "Document returned no data" }
                        check(n.toLong() <= limit - total) { "Selected EPUB exceeds the import limit" }
                        total += n
                        out.write(buffer, 0, n)
                    }
                    check(total > 0) { "Selected EPUB is empty" }
                    out.fd.sync()
                }
                check(!cancelled()) { "Import cancelled" }
                check(partial.renameTo(target)) { "Cannot publish snapshot" }
                check(!cancelled()) { "Import cancelled" }
                complete = true
                target
            } finally {
                if (!complete) { partial.delete(); target.delete(); dir.delete() }
            }
        }

    fun release(root: File, handle: String): Boolean {
        if (!Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").matches(handle)) return false
        val canonicalRoot = root.canonicalFile
        val dir = File(canonicalRoot, handle)
        if (dir.canonicalFile != dir.absoluteFile || dir.canonicalFile.parentFile != canonicalRoot) return false
        val file = File(dir, "book.epub")
        if (!file.isFile || !file.delete()) return false
        return dir.delete()
    }
}

/** Once per app process, recover only known files from an earlier process.
 * Never sweep again while any Flutter engine in this process may be inspecting.
 * This assumes the app uses one process/classloader; another Android process
 * sharing this cache would require cross-process ownership and locking.
 */
internal class EpubSnapshotSession {
    private var prepared = false
    @Synchronized fun prepare(root: File) {
        if (prepared) return
        prepared = true
        val canonicalRoot = root.canonicalFile
        canonicalRoot.listFiles()?.forEach { dir ->
            if (!dir.isDirectory || dir.canonicalFile != dir.absoluteFile || dir.canonicalFile.parentFile != canonicalRoot ||
                !Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").matches(dir.name)) return@forEach
            File(dir, "incoming.part").delete()
            File(dir, "book.epub").delete()
            dir.delete()
        }
    }
}
internal val epubSnapshotSession = EpubSnapshotSession()
