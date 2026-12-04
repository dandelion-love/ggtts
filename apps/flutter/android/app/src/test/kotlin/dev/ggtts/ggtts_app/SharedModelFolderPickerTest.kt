package dev.ggtts.ggtts_app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import io.flutter.plugin.common.MethodChannel
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], manifest = Config.NONE)
class SharedModelFolderPickerTest {
    private class Reply : MethodChannel.Result {
        var value: Any? = "pending"
        override fun success(result: Any?) { value = result }
        override fun error(code: String, message: String?, details: Any?) { error("$code: $message") }
        override fun notImplemented() { error("not implemented") }
    }

    @Test fun first_selection_suggests_documents_and_cancel_keeps_no_folder() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val picker = SharedModelFolderPicker(activity)
        val reply = Reply()
        picker.pick(reply)
        val launched = shadowOf(activity).nextStartedActivityForResult
        assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, launched.intent.action)
        val required = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
        assertEquals(required, launched.intent.flags and required)
        @Suppress("DEPRECATION")
        val initial = launched.intent.getParcelableExtra<Uri>(DocumentsContract.EXTRA_INITIAL_URI)
        assertEquals("com.android.externalstorage.documents", initial!!.authority)
        assertEquals("primary:Documents", DocumentsContract.getDocumentId(initial))
        assertTrue(picker.result(launched.requestCode, Activity.RESULT_CANCELED, null))
        assertNull(reply.value)
    }

    @Test fun previous_tree_is_suggested_and_invalid_input_falls_back() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val picker = SharedModelFolderPicker(activity)
        val previous = "content://example.documents/tree/previous"
        picker.pick(Reply(), previous)
        val first = shadowOf(activity).nextStartedActivityForResult
        @Suppress("DEPRECATION")
        val initial = first.intent.getParcelableExtra<Uri>(DocumentsContract.EXTRA_INITIAL_URI)
        assertEquals(previous, initial.toString())
        picker.result(first.requestCode, Activity.RESULT_CANCELED, null)
        picker.pick(Reply(), "file:///private/folder")
        val second = shadowOf(activity).nextStartedActivityForResult
        @Suppress("DEPRECATION")
        val fallback = second.intent.getParcelableExtra<Uri>(DocumentsContract.EXTRA_INITIAL_URI)
        assertEquals("primary:Documents", DocumentsContract.getDocumentId(fallback!!))
        picker.result(second.requestCode, Activity.RESULT_CANCELED, null)
    }

    @Test fun older_android_opens_picker_without_unsupported_hint() {
        val original = Build.VERSION.SDK_INT
        try {
            ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", 25)
            val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
            val picker = SharedModelFolderPicker(activity)
            val reply = Reply()
            picker.pick(reply, "content://example.documents/tree/previous")
            val launched = shadowOf(activity).nextStartedActivityForResult
            assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, launched.intent.action)
            assertFalse(launched.intent.hasExtra(DocumentsContract.EXTRA_INITIAL_URI))
            assertTrue(picker.result(launched.requestCode, Activity.RESULT_CANCELED, null))
            assertNull(reply.value)
        } finally {
            ReflectionHelpers.setStaticField(Build.VERSION::class.java, "SDK_INT", original)
        }
    }
}
