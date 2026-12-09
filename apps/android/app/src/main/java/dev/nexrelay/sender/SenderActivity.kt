package dev.nexrelay.sender

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import com.journeyapps.barcodescanner.ScanOptions
import java.io.File
import java.security.MessageDigest
import java.security.SecureRandom

class SenderActivity : Activity() {
    companion object {
        private const val SCAN = 1
        init { System.loadLibrary("nexrelay_android") }
    }

    private lateinit var scan: Button
    private lateinit var status: TextView
    private external fun sendFile(ticket: String, source: String): Long

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val inset = (24 * resources.displayMetrics.density).toInt()
            setPadding(inset, inset * 2, inset, inset)
        }
        scan = Button(this).apply {
            text = "Scan Windows QR and send test file"
            setOnClickListener {
                val options = ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                    .setPrompt("Scan the invitation on your Windows receiver")
                    .setBeepEnabled(false)
                startActivityForResult(options.createScanIntent(this@SenderActivity), SCAN)
            }
        }
        status = TextView(this).apply {
            text = "Sends a 4 KiB file generated on this phone."
            setTextIsSelectable(true)
        }
        layout.addView(scan)
        layout.addView(status)
        setContentView(layout)
    }

    @Deprecated("Activity result callback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != SCAN || resultCode != RESULT_OK) return
        val ticket = data?.getStringExtra("SCAN_RESULT") ?: return
        scan.isEnabled = false
        status.text = "Sending test file…"
        Thread {
            val message = try {
                val bytes = ByteArray(4096).also { SecureRandom().nextBytes(it) }
                val file = File(filesDir, "hotspot-test.bin")
                file.writeBytes(bytes)
                val hash = MessageDigest.getInstance("SHA-256").digest(bytes)
                    .joinToString("") { "%02x".format(it) }
                val size = sendFile(ticket, file.absolutePath)
                "Windows confirmed $size bytes.\n\nSHA-256\n$hash"
            } catch (error: Exception) {
                "Transfer failed. ${error.message}"
            }
            runOnUiThread {
                scan.isEnabled = true
                status.text = message
            }
        }.start()
    }
}
