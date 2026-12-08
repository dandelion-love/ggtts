// Shared by the system engine and the apps that host it.
package ggtts.system

/** An injected logging callback must never alter the operation being logged. */
fun bestEffortLog(sink: (String) -> Unit): (String) -> Unit = { message ->
    try { sink(message) } catch (_: Throwable) {}
}
