package dev.ggtts.ggtts_app

import android.app.Dialog
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.ByteArrayInputStream
import java.io.File
import java.security.MessageDigest

class MainActivity : FlutterActivity() {
    private val modelPicker by lazy { ModelFilePicker(this) }
    private val epubPicker by lazy { EpubFilePicker(this) }
    private val sharedText = SharedTextQueue()
    private var sharedTextChannel: MethodChannel? = null
    private var sharedModelStorage: SharedModelStorage? = null
    private val sharedModelFolderPicker by lazy { SharedModelFolderPicker(this) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // A task started again from the recent apps still holds its old intent, whose text was already offered.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            acceptSharedText(intent)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        acceptSharedText(intent)
    }

    private fun acceptSharedText(intent: Intent?) {
        if (intent == null) return
        try {
            @Suppress("DEPRECATION")
            val stream = intent.getParcelableExtra<android.os.Parcelable>(Intent.EXTRA_STREAM) as? android.net.Uri
            val incoming = IncomingText.of(
                intent.action, intent.type, packageName, intent.getCharSequenceExtra(Intent.EXTRA_TEXT),
                intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT), stream?.toString(), intent.dataString,
            )
            when (incoming) {
                null -> {}
                is IncomingText.Text -> if (sharedText.offer(incoming.text)) announceSharedText()
                is IncomingText.Refused -> if (sharedText.refuse(incoming.why)) announceSharedText()
                is IncomingText.File -> readSharedFile(incoming.uri)
            }
        } catch (_: RuntimeException) {
            // Malformed or unparcelable external intent: preserve the current draft.
        }
    }

    private fun announceSharedText() {
        sharedTextChannel?.invokeMethod("available", null)
    }

    /** Off the main thread: the app that offers the file may be slow to hand it over. */
    private fun readSharedFile(uri: String) {
        val resolver = applicationContext.contentResolver
        kotlin.concurrent.thread(name = "shared-text") {
            val item = try {
                resolver.openInputStream(android.net.Uri.parse(uri))!!.use(sharedText::read)
            } catch (_: Exception) {
                SharedTextQueue.Item(null, TextRefusal.UNAVAILABLE)
            }
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                val why = item.refusal
                if (if (why == null) sharedText.offer(item.text) else sharedText.refuse(why)) announceSharedText()
            }
        }
    }

    private var active = false
    private var closeActive: (() -> Unit)? = null

    override fun onStop() {
        // A read with its service plays on (#1516). Without one (a benchmark, a voice preview, or a service that
        // Android refused) the sound ends with the screen, as Android may stop the process at any moment.
        if (ReadPlayback.silencesOnLeaving(this)) AndroidPlaybackBridge.interruptActive()
        super.onStop()
    }

    /** Back on the reader's first page closes the app, and the read with it. While one plays on, leave it open. */
    override fun popSystemNavigator(): Boolean =
        if (ReadPlayback.playsOn(this)) moveTaskToBack(true) else super.popSystemNavigator()

    override fun onDestroy() {
        modelPicker.close()
        epubPicker.close()
        sharedModelStorage?.close()
        sharedModelFolderPicker.close()
        closeActive?.invoke()
        // This screen's read ends with it: nothing is left to make or control it, but sound already queued would play.
        if (ReadPlayback.silencesOnLeaving(this) || ReadPlayback.playsOn(this)) AndroidPlaybackBridge.interruptActive()
        ReadPlayback.gone(this)
        BackgroundWork.stopOf(this)
        super.onDestroy()
        SystemEngineChannel.screenGone(this)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val messengerForVoice = flutterEngine.dartExecutor.binaryMessenger
        MethodChannel(messengerForVoice, "ggtts/voice", io.flutter.plugin.common.StandardMethodCodec.INSTANCE,
            messengerForVoice.makeBackgroundTaskQueue()).setMethodCallHandler { call, result ->
            if (call.method != "prepare") {
                result.notImplemented()
            } else try {
                result.success(VoiceEncoder.prepare(applicationContext,
                    requireNotNull(call.argument<String>("path")),
                    requireNotNull(call.argument<String>("transcript"))))
            } catch (_: Exception) {
                result.error("prepare", "Could not prepare voice", null)
            } catch (_: LinkageError) {
                result.error("unavailable", "Encoder unavailable", null)
            }
        }
        // Only a debuggable, explicitly instrumented build reads this private
        // bootstrap file. The token is never passed in an intent or log.
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/diagnostics")
            .setMethodCallHandler { call, result ->
                if (call.method != "token" || applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) {
                    result.notImplemented()
                } else {
                    val token = runCatching { File(filesDir, "ggtts-diagnostics-token").readText().trim() }.getOrNull()
                    result.success(token?.takeIf { it.matches(Regex("[0-9a-f]{64}")) })
                }
            }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/benchmark_device")
            .setMethodCallHandler { call, result ->
                if (call.method == "thermal") {
                    // Battery temperature (tenths of a degree in the sticky broadcast) and Android's
                    // thermal status (0 none to 6 shutdown, API 29+), for the live-read benchmark.
                    val battery = registerReceiver(null, android.content.IntentFilter(android.content.Intent.ACTION_BATTERY_CHANGED))
                    val tenths = battery?.getIntExtra(android.os.BatteryManager.EXTRA_TEMPERATURE, Int.MIN_VALUE)
                    val power = getSystemService(android.content.Context.POWER_SERVICE) as? android.os.PowerManager
                    result.success(mapOf(
                        "battery_c" to tenths?.takeIf { it != Int.MIN_VALUE }?.let { it / 10.0 },
                        "status" to if (android.os.Build.VERSION.SDK_INT >= 29) power?.currentThermalStatus else null
                    ))
                } else if (call.method != "info") result.notImplemented() else result.success(mapOf(
                    "manufacturer" to android.os.Build.MANUFACTURER,
                    "model" to android.os.Build.MODEL,
                    "device" to android.os.Build.DEVICE,
                    "android_sdk" to android.os.Build.VERSION.SDK_INT,
                    "soc_model" to if (android.os.Build.VERSION.SDK_INT >= 31) android.os.Build.SOC_MODEL else null,
                    "debuggable" to (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0),
                    "app_version" to runCatching { packageManager.getPackageInfo(packageName, 0).versionName }.getOrNull()
                ))
            }
        sharedTextChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/shared_text").also { channel ->
            channel.setMethodCallHandler { call, result ->
                if (call.method == "take") {
                    val item = sharedText.take()
                    val why = item?.refusal
                    if (why == null) result.success(item?.text) else result.error(why.code, null, null)
                } else result.notImplemented()
            }
        }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/model_picker")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "pick", "pickDocument" -> modelPicker.pick(call.argument<String>("kind"), result, call.method == "pickDocument")
                    "settleDocuments" -> try {
                        modelPicker.settleDocuments(requireNotNull(call.argument<List<String>>("keep")))
                        result.success(null)
                    } catch (_: Exception) { result.error("grant_cleanup", "Could not release unused document access.", null) }
                    "describe", "sha256" -> modelPicker.examine(call.method, call.argument<String>("uri"), result)
                    else -> result.notImplemented()
                }
            }
        val diagnosticsStorage = applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0 &&
            File(filesDir, "ggtts-diagnostics-token").isFile
        sharedModelStorage = SharedModelStorage(applicationContext.contentResolver, diagnosticsStorage).also { storage ->
            MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/shared_model_storage")
                .setMethodCallHandler { call, result ->
                    if (call.method == "chooseFolder") sharedModelFolderPicker.pick(result, call.argument<String>("initialTree"))
                    else storage.handle(call, result)
                }
        }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/epub_picker")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "pick" -> epubPicker.pick(result)
                    "cancel" -> { epubPicker.cancel(); result.success(null) }
                    "release" -> result.success(epubPicker.release(call.argument<String>("handle")))
                    else -> result.notImplemented()
                }
            }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, SystemEngineChannel.NAME)
            .setMethodCallHandler { call, result -> SystemEngineChannel.handle(applicationContext, this, call, result) }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, DeviceRoom.NAME)
            .setMethodCallHandler { call, result -> DeviceRoom.handle(applicationContext, call, result) }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, ModelDownloadService.NAME)
            .setMethodCallHandler { call, result -> ModelDownloadService.handle(this, call, result) }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, AppUpdateDownloadService.NAME)
            .setMethodCallHandler { call, result -> AppUpdateDownloadService.handle(this, call, result) }
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, AppUpdater.NAME)
            .setMethodCallHandler { call, result -> AppUpdater.handle(this, call, result) }
        val exportChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, AudiobookExportService.NAME)
        exportChannel.setMethodCallHandler { call, result -> AudiobookExportService.handle(this, call, result) }
        BackgroundWork.channels[BackgroundWorkKind.EXPORT] = exportChannel
        val queueChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, BackgroundWorkKind.QUEUE.channel)
        queueChannel.setMethodCallHandler { call, result ->
            BackgroundWork.handleOwned(this, BackgroundWorkKind.QUEUE, queueChannel, call, result)
        }
        val readChannel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, ReadPlaybackService.NAME)
        readChannel.setMethodCallHandler { call, result -> ReadPlayback.handle(this, readChannel, call, result) }
        val messengerForExport = flutterEngine.dartExecutor.binaryMessenger
        MethodChannel(messengerForExport, SafAudiobookFolder.NAME, io.flutter.plugin.common.StandardMethodCodec.INSTANCE,
            messengerForExport.makeBackgroundTaskQueue()).setMethodCallHandler { call, result ->
            SafAudiobookFolder.handle(applicationContext.contentResolver, call, result)
        }
        MethodChannel(messengerForExport, ReadFiles.NAME, io.flutter.plugin.common.StandardMethodCodec.INSTANCE,
            messengerForExport.makeBackgroundTaskQueue()).setMethodCallHandler { call, result ->
            ReadFiles.handle(this, call, result)
        }
        AndroidPlaybackBridge.configure(applicationContext)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "ggtts/shared_feedback")
            .setMethodCallHandler { call, result ->
                if (call.method == "forget") {
                    // The read is being deleted, and the draft of its feedback with it.
                    val gone = call.argument<String>("digest")
                    if (gone != null && gone.matches(Regex("[0-9a-f]{64}"))) draftFile(gone).delete()
                    result.success(null)
                    return@setMethodCallHandler
                }
                if (call.method != "open") { result.notImplemented(); return@setMethodCallHandler }
                val input = call.argument<String>("input")
                val digest = call.argument<String>("digest")
                if (active || input == null || digest == null || input.length > 16000000 ||
                    !digest.matches(Regex("[0-9a-f]{64}")) ||
                    input.any { it == '<' || it == '>' || it == '&' } ||
                    sha(input.toByteArray(Charsets.UTF_8)) != digest) {
                    result.error("invalid", "Feedback input unavailable", null)
                    return@setMethodCallHandler
                }
                try {
                    // The template is read from the APK's Flutter asset bundle, never from the channel.
                    val assetKey = io.flutter.FlutterInjector.instance().flutterLoader()
                        .getLookupKeyForAsset("assets/feedback-page.html")
                    val template = assets.open(assetKey).bufferedReader(Charsets.UTF_8).use { it.readText() }
                    val page = FeedbackPage.adapt(template, input, digest)
                    showPage(page, digest, result)
                } catch (_: Exception) {
                    result.error("host", "Feedback page unavailable", null)
                }
            }
    }

    @Deprecated("Uses FlutterActivity's activity-result callback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        modelPicker.result(requestCode, resultCode, data)
        epubPicker.result(requestCode, resultCode, data)
        sharedModelFolderPicker.result(requestCode, resultCode, data)
    }

    private fun draftFile(digest: String) = File(filesDir, "feedback-draft-$digest.json")

    private fun showPage(page: String, digest: String, result: MethodChannel.Result) {
        active = true
        val draft = FeedbackDraft(draftFile(digest))
        val dialog = Dialog(this, android.R.style.Theme_Material_Light_NoActionBar_Fullscreen)
        val view = WebView(this)
        var returned = false
        fun finish(value: String?) {
            if (returned) return
            returned = true
            active = false
            closeActive = null
            result.success(value)
            view.removeJavascriptInterface("FeedbackHost")
            view.stopLoading()
            dialog.dismiss()
            view.destroy()
        }
        closeActive = { finish(null) }
        val bridge = object {
            @JavascriptInterface fun save(json: String): Boolean = draft.save(json)
            @JavascriptInterface fun load(): String = draft.load()
            @JavascriptInterface fun submit(json: String) {
                if (json.toByteArray(Charsets.UTF_8).size > 1048576) return
                runOnUiThread { finish(json) }
            }
        }
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = false
            allowFileAccess = false
            allowContentAccess = false
            @Suppress("DEPRECATION")
            allowFileAccessFromFileURLs = false
            @Suppress("DEPRECATION")
            allowUniversalAccessFromFileURLs = false
            blockNetworkLoads = true
            mediaPlaybackRequiresUserGesture = true
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true
            @Suppress("DEPRECATION")
            override fun shouldOverrideUrlLoading(view: WebView, url: String) = true
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
                if (FeedbackPage.mediaAllowed(request.url.toString())) null
                else WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(ByteArray(0)))
            override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                if (url != ORIGIN) view.stopLoading()
            }
        }
        view.addJavascriptInterface(bridge, "FeedbackHost")
        dialog.setContentView(view, ViewGroup.LayoutParams(-1, -1))
        dialog.setOnCancelListener { finish(null) }
        view.loadDataWithBaseURL(ORIGIN, page, "text/html", "UTF-8", null)
        dialog.show()
    }

    companion object {
        private const val ORIGIN = "https://offline.ggtts.invalid/"
        private fun sha(data: ByteArray) = MessageDigest.getInstance("SHA-256")
            .digest(data).joinToString("") { "%02x".format(it) }

    }
}
