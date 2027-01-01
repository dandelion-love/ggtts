package ggtts.sample

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import java.io.File
import java.io.IOException
import java.util.concurrent.Executors

/** One screen: choose the two model files, load them, type a line, speak it, stop it. */
class MainActivity : Activity() {
    private val speaker = Speaker()
    /** ggtts's calls block, and one engine takes one at a time, so they all run here. */
    private val worker = Executors.newSingleThreadExecutor()
    private var busy = false
    private var loaded = false
    private var reading: Reading? = null
    /** Set when the screen closes, so that a copy running on the worker ends too. */
    @Volatile private var closed = false

    private val model by lazy { File(filesDir, "model.gguf") }
    private val codec by lazy { File(filesDir, "codec.gguf") }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.main)
        button(R.id.choose_model).setOnClickListener { choose(CHOOSE_MODEL) }
        button(R.id.choose_codec).setOnClickListener { choose(CHOOSE_CODEC) }
        button(R.id.load).setOnClickListener { load() }
        button(R.id.speak).setOnClickListener { speak() }
        button(R.id.stop).setOnClickListener { stop() }
        filesDir.listFiles { _, name -> name.endsWith(PART) }?.forEach { it.delete() } // left by a copy that was killed
        show(filesStatus())
    }

    private fun load() {
        loaded = false
        work(getString(R.string.status_loading)) {
            speaker.load(model, codec)
            runOnUiThread { loaded = true }
            getString(R.string.status_loaded)
        }
    }

    private fun speak() {
        val text = findViewById<EditText>(R.id.text).text.toString()
        val now = Reading().also { reading = it }
        work(getString(R.string.status_speaking)) {
            getString(if (speaker.speak(text, now)) R.string.status_done else R.string.status_stopped)
        }
    }

    private fun stop() {
        reading?.stop()
        show(getString(R.string.status_stopping))
    }

    /** Leaving the screen ends a read. To go on in the background, an app needs a foreground service. */
    override fun onStop() {
        super.onStop()
        if (reading != null) stop()
    }

    override fun onDestroy() {
        super.onDestroy()
        closed = true
        worker.execute { speaker.close() }
        worker.shutdown()
    }

    /** Run [job] on the worker, then show the line it returns, or the error it threw. */
    private fun work(status: String, job: () -> String) {
        busy = true
        show(status)
        worker.execute {
            val line = try {
                job()
            } catch (e: Exception) {
                getString(R.string.error, e.message ?: e.javaClass.simpleName)
            } catch (e: LinkageError) { // the native library did not load
                if ("arm64-v8a" in Build.SUPPORTED_ABIS) getString(R.string.error, e.message ?: e.javaClass.simpleName)
                else getString(R.string.error_abi)
            }
            runOnUiThread {
                busy = false
                reading = null
                show(line)
            }
        }
    }

    private fun show(status: String) {
        findViewById<TextView>(R.id.status).text = status
        button(R.id.choose_model).isEnabled = !busy
        button(R.id.choose_codec).isEnabled = !busy
        button(R.id.load).isEnabled = !busy && model.isFile && codec.isFile
        button(R.id.speak).isEnabled = !busy && loaded
        button(R.id.stop).isEnabled = reading != null
    }

    private fun filesStatus() =
        getString(if (model.isFile && codec.isFile) R.string.status_ready_to_load else R.string.status_choose)

    private fun button(id: Int): Button = findViewById(id)

    private fun choose(request: Int) {
        val picker = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        @Suppress("DEPRECATION") // its replacement needs AndroidX, which this sample leaves out
        startActivityForResult(picker, request)
    }

    @Deprecated("see choose")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        val uri = data?.data
        if (result != RESULT_OK || uri == null) return
        val file = if (request == CHOOSE_MODEL) model else codec
        work(getString(R.string.status_copying, file.name, 0)) {
            copy(uri, file)
            filesStatus()
        }
    }

    /** ggtts opens files by path, and the picker gives none, so keep a copy in the app's own storage. */
    private fun copy(from: Uri, to: File) {
        val part = File.createTempFile(to.name, PART, filesDir) // its own name, so two copies never write to one file
        try {
            val source = contentResolver.openInputStream(from) ?: throw IOException(getString(R.string.error_open))
            source.use { input ->
                part.outputStream().use { output ->
                    val buffer = ByteArray(1 shl 20)
                    var copied = 0L
                    while (!closed) {
                        val n = input.read(buffer)
                        if (n < 0) break
                        output.write(buffer, 0, n)
                        val before = copied shr 24
                        copied += n
                        if (copied shr 24 != before) { // every 16 MB
                            val status = getString(R.string.status_copying, to.name, (copied shr 20).toInt())
                            runOnUiThread { show(status) }
                        }
                    }
                }
            }
            if (closed) return // a partial copy
            if (!part.renameTo(to)) throw IOException(getString(R.string.error_save))
        } finally {
            part.delete() // gone already if the rename worked
        }
    }

    private companion object {
        const val CHOOSE_MODEL = 1
        const val CHOOSE_CODEC = 2
        const val PART = ".part"
    }
}
