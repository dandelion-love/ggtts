package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.util.Log
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors

/** Serializes provider I/O away from the UI thread and owns temporary documents. */
internal class SharedModelStorage(private val resolver: ContentResolver, private val diagnostics: Boolean = false) {
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private val transactions = SharedModelTransactions(SafSharedModelBackend(resolver))
    private val leases = SharedModelLeaseHandoff(ProcessSharedModelLeases)
    private val manualLeases = SharedModelLeaseHandoff(ProcessManualModelLeases)
    private val diagnosticDocuments = mutableSetOf<String>()
    @Volatile private var closed = false

    init { ProcessSharedModelLeases.configure(resolver); ProcessManualModelLeases.configure(resolver) }

    fun handle(call: MethodCall, result: MethodChannel.Result) {
        if (call.method !in setOf("findVerified", "retirePartials", "begin", "write", "commit", "abort", "openLease", "claimLease", "releaseLease", "openManualLease", "claimManualLease", "releaseManualLease", "deleteDiagnosticDocument", "deleteRetiredDecoder")) {
            result.notImplemented(); return
        }
        if (closed) { result.error("closed", "Shared storage is unavailable.", null); return }
        try {
            worker.execute {
                val outcome = runCatching {
                    when (call.method) {
                        "findVerified" -> findSharedModel(
                            resolver,
                            requireNotNull(call.argument<String>("tree")),
                            requireNotNull(call.argument<String>("filename")),
                            requireNotNull(call.argument<Number>("size")).toLong(),
                            requireNotNull(call.argument<String>("sha256")),
                        )
                        "begin" -> if (call.argument<Boolean>("resumable") == true) {
                            transactions.begin(
                                requireNotNull(call.argument<String>("tree")),
                                requireNotNull(call.argument<String>("filename")),
                                requireNotNull(call.argument<Number>("size")).toLong(),
                                requireNotNull(call.argument<String>("sha256")),
                                resumable = true,
                            ).let { mapOf("token" to it.token, "kept" to it.kept) }
                        } else {
                            transactions.begin(
                                requireNotNull(call.argument<String>("tree")),
                                requireNotNull(call.argument<String>("filename")),
                                requireNotNull(call.argument<Number>("size")).toLong(),
                                requireNotNull(call.argument<String>("sha256")),
                            )
                        }
                        "write" -> { transactions.write(requireNotNull(call.argument<String>("token")),
                            requireNotNull(call.argument<ByteArray>("bytes"))); null }
                        "commit" -> transactions.commit(requireNotNull(call.argument<String>("token"))).also {
                            if (diagnostics) diagnosticDocuments.add(it)
                        }
                        "retirePartials" -> {
                            val wanted = requireNotNull(call.argument<List<*>>("keep")).map { raw ->
                                val item = raw as Map<*, *>
                                (item["size"] as Number).toLong() to (item["sha256"] as String)
                            }
                            transactions.retire(requireNotNull(call.argument<String>("tree")), wanted)
                                .let { mapOf("deleted" to it.deleted, "failed" to it.failed) }
                        }
                        "abort" -> { transactions.abort(requireNotNull(call.argument<String>("token")),
                            keep = call.argument<Boolean>("keep") == true); null }
                        "openLease" -> {
                            val files = requireNotNull(call.argument<List<*>>("files")).map { raw ->
                                val item = raw as Map<*, *>
                                SharedModelReadSpec(item["role"] as String, item["uri"] as String,
                                    (item["size"] as Number).toLong(), item["sha256"] as String)
                            }
                            val lease = leases.open(requireNotNull(call.argument<String>("tree")), files)
                            mapOf("token" to lease.token, "paths" to lease.paths)
                        }
                        "claimLease" -> { leases.claim(requireNotNull(call.argument<String>("token"))); null }
                        "releaseLease" -> { leases.release(requireNotNull(call.argument<String>("token"))); null }
                        "openManualLease" -> {
                            val files = requireNotNull(call.argument<List<*>>("files")).map { raw ->
                                val item = raw as Map<*, *>
                                // Manual files have no publisher pin. The reader checks
                                // the exact persisted grant and seekability instead.
                                SharedModelReadSpec(item["role"] as String, item["uri"] as String, 1L, "0".repeat(64))
                            }
                            val lease = manualLeases.open("", files)
                            mapOf("token" to lease.token, "paths" to lease.paths)
                        }
                        "claimManualLease" -> { manualLeases.claim(requireNotNull(call.argument<String>("token"))); null }
                        "releaseManualLease" -> { manualLeases.release(requireNotNull(call.argument<String>("token"))); null }
                        "deleteRetiredDecoder" -> deleteRetiredDecoder(
                            requireNotNull(call.argument<String>("tree")),
                            requireNotNull(call.argument<String>("uri")),
                        )
                        else -> {
                            val uri = requireNotNull(call.argument<String>("uri"))
                            check(diagnostics && uri in diagnosticDocuments)
                            check(DocumentsContract.deleteDocument(resolver, Uri.parse(uri)))
                            diagnosticDocuments.remove(uri)
                            null
                        }
                    }
                }
                main.post {
                    outcome.fold({ result.success(it) }, {
                        val message = if (it.suppressed.isNotEmpty())
                            "Could not complete the shared model operation or its cleanup."
                        else "Could not complete the shared model operation."
                        result.error(sharedStorageErrorCode(it), message, it.javaClass.simpleName)
                    })
                }
            }
        } catch (_: Exception) {
            result.error("closed", "Shared storage is unavailable.", null)
        }
    }

    internal fun storageResolver(): ContentResolver = resolver

    fun close() {
        if (closed) return
        closed = true
        try {
            worker.execute {
                try { leases.close() } catch (_: Exception) { Log.w("ggtts-storage", "Unclaimed model lease cleanup failed") }
                try { manualLeases.close() } catch (_: Exception) { Log.w("ggtts-storage", "Unclaimed manual lease cleanup failed") }
                finally { transactions.close() }
            }
        } finally { worker.shutdown() }
    }
}
