package dev.nexrelay.sender

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import com.journeyapps.barcodescanner.ScanOptions
import org.json.JSONObject
import java.io.File

class SenderActivity : Activity() {
    companion object {
        private const val SCAN = 1
        private const val PAIR_PREFIX = "nexrelay-pair:"
        init { System.loadLibrary("nexrelay_android") }
    }

    private lateinit var vault: DeviceVault
    private lateinit var action: Button
    private lateinit var forget: Button
    private lateinit var status: TextView
    private var peer: String? = null
    private var busy = false
    private val sharing get() = intent.action == Intent.ACTION_SEND
    private external fun trustedCall(
        operation: String, identity: String, peer: String, payload: String, source: String
    ): String

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        vault = DeviceVault(this)
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val inset = (24 * resources.displayMetrics.density).toInt()
            setPadding(inset, inset * 2, inset, inset)
        }
        layout.addView(TextView(this).apply {
            text = if (sharing) "Share to NexRelay" else "NexRelay"
            textSize = 26f
        })
        status = TextView(this).apply { setTextIsSelectable(true) }
        action = Button(this).apply { setOnClickListener { if (peer == null) scan() else send() } }
        forget = Button(this).apply {
            text = "Forget device"
            setOnClickListener {
                AlertDialog.Builder(this@SenderActivity).setMessage("Forget My PC?")
                    .setNegativeButton("Cancel", null)
                    .setPositiveButton("Forget") { _, _ ->
                        try {
                            vault.forget("peer")
                            peer = null
                            status.text = "Pair this phone with your PC."
                            refresh()
                        } catch (error: Exception) { status.text = error.message }
                    }.show()
            }
        }
        layout.addView(status)
        layout.addView(action)
        layout.addView(forget)
        setContentView(layout)
        try {
            peer = vault.read("peer")
            status.text = if (peer == null) "Pair this phone with your PC." else "My PC is paired."
            refresh()
            if (peer != null && sharing) checkAvailability()
        } catch (error: Exception) {
            status.text = "Could not load devices. ${error.message}"
            action.isEnabled = false
            forget.isEnabled = false
        }
    }

    private fun refresh() {
        action.text = if (peer == null) "Add device" else "My PC"
        action.isEnabled = !busy && (peer == null || sharing)
        forget.visibility = if (peer == null) android.view.View.GONE else android.view.View.VISIBLE
        forget.isEnabled = !busy
    }

    private fun identity(): String = vault.read("identity") ?: trustedCall(
        "identity", "", "", Build.MODEL.trim().take(24).ifEmpty { "Android phone" }, ""
    ).also { vault.save("identity", it) }

    private fun runWork(message: String, work: () -> String) {
        busy = true
        refresh()
        status.text = message
        Thread {
            val result = try { work() } catch (error: Exception) {
                error.message ?: "Could not complete the request."
            }
            runOnUiThread {
                if (!isDestroyed) {
                    busy = false
                    status.text = result
                    refresh()
                }
            }
        }.start()
    }

    private fun scan() {
        val options = ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE)
            .setPrompt("Scan Add device in the Windows inbox").setBeepEnabled(false)
        startActivityForResult(options.createScanIntent(this), SCAN)
    }

    @Deprecated("Activity result callback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != SCAN || resultCode != RESULT_OK) return
        val qr = data?.getStringExtra("SCAN_RESULT") ?: return
        if (!qr.startsWith(PAIR_PREFIX)) {
            status.text = "Open Add device in the Windows inbox and scan its QR."
            return
        }
        AlertDialog.Builder(this).setMessage("Pair with the PC showing this QR?")
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Pair") { _, _ ->
                runWork("Approve this phone on Windows…") {
                    val approved = trustedCall("pair", identity(), "", qr.removePrefix(PAIR_PREFIX), "")
                    vault.save("peer", approved)
                    peer = approved
                    "My PC is paired. ${if (sharing) "Tap My PC to send." else "Use Share → NexRelay from another app."}"
                }
            }.show()
    }

    private fun checkAvailability() {
        runWork("Finding My PC…") {
            share(JSONObject().put("kind", "Probe"))
            "My PC is available."
        }
    }

    private fun share(item: JSONObject, file: File? = null) {
        val wifi = applicationContext.getSystemService(WifiManager::class.java)
        val lock = wifi.createMulticastLock("NexRelay discovery")
        lock.acquire()
        try {
            trustedCall("share", identity(), checkNotNull(peer), item.toString(), file?.absolutePath ?: "")
        } finally { lock.release() }
    }

    private fun send() {
        @Suppress("DEPRECATION")
        val uri = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        runWork("Sending to My PC…") {
            if (uri != null) sendFile(uri)
            else share(JSONObject().put("kind", "Text").put("text", requireNotNull(text) { "No shared text or file." }))
            "Delivered to the Windows inbox."
        }
    }

    private fun sendFile(uri: Uri) {
        require(uri.scheme == "content") { "Choose a file from Gallery or Files." }
        val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
            ?.map { if (it.isISOControl() || it == '/' || it == '\\') '_' else it }
            ?.joinToString("")
            ?.take(60)?.takeIf { it.isNotBlank() } ?: "Shared file"
        val file = File.createTempFile("share-", ".part", cacheDir)
        try {
            checkNotNull(contentResolver.openInputStream(uri)) { "Could not open the shared file." }.use { input ->
                file.outputStream().use { output ->
                    val buffer = ByteArray(65536)
                    var total = 0L
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) break
                        total += count
                        require(total <= 1024L * 1024 * 1024) { "The file exceeds 1 GiB." }
                        output.write(buffer, 0, count)
                    }
                }
            }
            share(JSONObject().put("kind", "File").put("name", name), file)
        } finally { file.delete() }
    }
}
