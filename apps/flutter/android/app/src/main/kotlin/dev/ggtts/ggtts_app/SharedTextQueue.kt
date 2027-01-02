package dev.ggtts.ggtts_app

import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException

/** Why text from another app was not taken; the reader has the words for each ([code] on ggtts/shared_text). */
internal enum class TextRefusal(val code: String) {
    EMPTY("empty"), TOO_LONG("too_long"), NOT_TEXT("not_text"), UNAVAILABLE("unavailable")
}

/** What another app's intent brought. It never starts a read: the person chooses what to do with it. */
internal sealed interface IncomingText {
    data class Text(val text: CharSequence?) : IncomingText
    /** A text file, by the content URI that Android let this app read. */
    data class File(val uri: String) : IncomingText
    data class Refused(val why: TextRefusal) : IncomingText

    companion object {
        /**
         * Shared text or a shared file (SEND), a passage picked with "Read aloud" (PROCESS_TEXT), or a file opened
         * with the reader (VIEW). Null for anything else, such as a launch. [own] is this app's package: a file of
         * its own providers is refused, as the app that asks could not read it itself.
         */
        fun of(
            action: String?, mime: String?, own: String, shared: CharSequence? = null, selected: CharSequence? = null,
            stream: String? = null, data: String? = null,
        ): IncomingText? {
            val plain = mime?.substringBefore(';')?.trim()?.lowercase() == "text/plain"
            return when (action) {
                "android.intent.action.SEND" -> when {
                    !plain -> null
                    !shared.isNullOrBlank() || stream == null -> Text(shared)
                    else -> file(stream, own)
                }
                "android.intent.action.PROCESS_TEXT" -> if (plain) Text(selected) else null
                "android.intent.action.VIEW" -> if (plain && data != null) file(data, own) else null
                else -> null
            }
        }

        /** A provider's name as apps write it, after the number of a work profile where there is one. */
        private val document = Regex("content://(?:[0-9]+@)?([A-Za-z0-9._-]+)/.+", RegexOption.DOT_MATCHES_ALL)

        /**
         * Only a document that Android hands over: a path is another app's word, not a permission. Android decodes
         * the provider's name before it looks for it, so a name with anything to decode is refused, not compared.
         */
        private fun file(uri: String, own: String): IncomingText {
            val authority = document.matchEntire(uri)?.groupValues?.get(1)
            return if (authority == null || authority == own || authority.startsWith("$own.")) {
                Refused(TextRefusal.UNAVAILABLE)
            } else File(uri)
        }
    }
}

/** In-memory, bounded FIFO. A rejected share never replaces an earlier draft. */
internal class SharedTextQueue(
    private val maxChars: Int = 100_000,
    private val maxItems: Int = 8,
) {
    /** One thing for the reader: [text] to offer, or why there is none. */
    data class Item(val text: String?, val refusal: TextRefusal? = null)

    private val pending = ArrayDeque<Item>()

    /** Queues [text], or the reason why it is refused. False where the queue is full and nothing was added. */
    fun offer(text: CharSequence?): Boolean {
        val value = text?.toString() ?: ""
        return when {
            value.isBlank() -> refuse(TextRefusal.EMPTY)
            value.length > maxChars -> refuse(TextRefusal.TOO_LONG)
            !wellFormed(value) -> refuse(TextRefusal.NOT_TEXT)
            else -> add(Item(value))
        }
    }

    fun refuse(why: TextRefusal): Boolean = add(Item(null, why))

    private fun add(item: Item): Boolean {
        if (pending.size >= maxItems) return false
        pending.addLast(item)
        return true
    }

    /**
     * Reads a text file: UTF-8, with or without a byte order mark. A file that is longer than the reader takes, or is
     * not UTF-8, is refused whole rather than cut or guessed at.
     */
    fun read(input: InputStream): Item {
        // No character takes more than three bytes for each of its UTF-16 units; three more for the mark.
        val limit = maxChars * 3 + 3
        val bytes = ByteArray(limit + 1)
        var n = 0
        while (n < bytes.size) {
            val got = input.read(bytes, n, bytes.size - n)
            if (got < 0) break
            n += got
        }
        if (n > limit) return Item(null, TextRefusal.TOO_LONG)
        val text = try {
            Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes, 0, n)).toString()
        } catch (_: CharacterCodingException) {
            return Item(null, TextRefusal.NOT_TEXT)
        }
        return Item(text.removePrefix("\uFEFF").replace("\r\n", "\n").replace('\r', '\n'))
    }

    fun take(): Item? = pending.removeFirstOrNull()

    private fun wellFormed(value: String): Boolean {
        var i = 0
        while (i < value.length) {
            val c = value[i]
            if (Character.isHighSurrogate(c)) {
                if (i + 1 >= value.length || !Character.isLowSurrogate(value[i + 1])) return false
                i += 2
            } else {
                if (Character.isLowSurrogate(c) || c == '\u0000') return false
                i++
            }
        }
        return true
    }
}
