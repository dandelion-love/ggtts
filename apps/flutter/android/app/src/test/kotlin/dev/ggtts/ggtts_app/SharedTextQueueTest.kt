package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class SharedTextQueueTest {
    private val own = "dev.ggtts.ggtts_app"

    @Test fun unicodeFifoAndBoundedRefusal() {
        val queue = SharedTextQueue(maxChars = 12, maxItems = 2)
        val first = "\u4eca\u65e5\ud840\udc00"
        val second = "\u9999\u6e2f"
        assertTrue(queue.offer(first))
        assertTrue(queue.offer(second))
        assertFalse(queue.offer("overflow"))
        assertEquals(first, queue.take()?.text)
        assertEquals(second, queue.take()?.text)
        assertNull(queue.take())
    }

    @Test fun refusedTextSaysWhyAndKeepsItsPlace() {
        val queue = SharedTextQueue(maxChars = 3)
        queue.offer("ok")
        val refused = listOf(
            "" to TextRefusal.EMPTY, null to TextRefusal.EMPTY, " \n" to TextRefusal.EMPTY,
            "long" to TextRefusal.TOO_LONG, "\ud800" to TextRefusal.NOT_TEXT, "\u0000" to TextRefusal.NOT_TEXT,
        )
        for ((text, _) in refused) queue.offer(text)
        assertEquals("the earlier text is untouched", "ok", queue.take()?.text)
        for ((_, why) in refused) assertEquals(SharedTextQueue.Item(null, why), queue.take())
    }

    @Test fun eachWayInIsUnderstood() {
        fun of(action: String, mime: String?, shared: String? = null, selected: String? = null, stream: String? = null,
               data: String? = null) = IncomingText.of("android.intent.action.$action", mime, own, shared, selected, stream, data)
        assertEquals(IncomingText.Text("a"), of("SEND", "text/plain", shared = "a"))
        assertEquals(IncomingText.Text("a"), of("SEND", "text/plain; charset=utf-8", shared = "a", stream = "content://x/1"))
        assertEquals(IncomingText.File("content://x/1"), of("SEND", "text/plain", stream = "content://x/1"))
        assertEquals(IncomingText.File("content://x/1"), of("SEND", "text/plain", shared = "", stream = "content://x/1"))
        assertEquals("a work profile's file", IncomingText.File("content://10@media/1"), of("VIEW", "text/plain", data = "content://10@media/1"))
        assertEquals("nothing in it: refused as empty", IncomingText.Text(null), of("SEND", "text/plain"))
        assertEquals(IncomingText.Text("b"), of("PROCESS_TEXT", "text/plain", selected = "b"))
        assertEquals(IncomingText.File("content://x/1"), of("VIEW", "text/plain", data = "content://x/1"))
        assertNull(of("SEND", "text/html", shared = "a"))
        assertNull(of("VIEW", "application/pdf", data = "content://x/1"))
        assertNull(of("MAIN", null))
    }

    @Test fun onlyADocumentOfAnotherAppIsRead() {
        for (uri in listOf("file:///data/data/$own/files/x", "/sdcard/x.txt", "http://x/1", "content://$own.reads/x",
            "content://$own/x", "content://0@$own.reads/x",
            "content://dev%2Eggtts.ggtts_app.reads/x", "content://0%40$own.reads/x", "content://x@$own.reads/x",
            "content://$own.reads?/x", "CONTENT://$own.reads/x", "content://x")) {
            assertEquals(uri, IncomingText.Refused(TextRefusal.UNAVAILABLE),
                IncomingText.of("android.intent.action.VIEW", "text/plain", own, data = uri))
        }
    }

    @Test fun aTextFileIsReadWholeOrRefused() {
        val queue = SharedTextQueue(maxChars = 4)
        fun read(bytes: ByteArray) = queue.read(bytes.inputStream())
        assertEquals("\u4eca\u65e5", read("\uFEFF\u4eca\u65e5".toByteArray()).text)
        assertEquals("a\nb", read("a\r\nb".toByteArray()).text)
        assertEquals("\u4eca\u65e5\u5929\u6c23", read("\u4eca\u65e5\u5929\u6c23".toByteArray()).text)
        assertEquals(TextRefusal.TOO_LONG, read(ByteArray(16) { 'a'.code.toByte() }).refusal)
        assertEquals("Big5", TextRefusal.NOT_TEXT, read(byteArrayOf(0xA4.toByte(), 0xB5.toByte())).refusal)
        // Few enough bytes, but more characters than the reader takes: the queue refuses it.
        queue.offer(read("abcde".toByteArray()).text)
        assertEquals(TextRefusal.TOO_LONG, queue.take()?.refusal)
    }
}
