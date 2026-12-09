package dev.nexrelay.sender

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import androidx.core.app.NotificationCompat
import org.json.JSONObject
import java.io.File
import java.util.concurrent.CopyOnWriteArraySet
import java.util.concurrent.atomic.AtomicLong

class RelayEngine(private val context: Context) {
    companion object {
        const val CHANNEL_STATUS = "nexrelay_status"
        const val CHANNEL_INCOMING = "nexrelay_incoming"
    }

    private val vault = DeviceVault(context)
    val store = InboxStore(context)
    val saf = SafVault(context)

    private val mainHandler = Handler(Looper.getMainLooper())
    private val listeners = CopyOnWriteArraySet<() -> Unit>()
    private val nextTransferId = AtomicLong(1)

    private var listenerHandle: Long = 0L
    private var multicastLock: WifiManager.MulticastLock? = null

    @Volatile var peerJson: String? = null; private set
    @Volatile var peerName: String = ""; private set
    @Volatile var peerFingerprint: String = ""; private set
    @Volatile var listening: Boolean = false; private set
    @Volatile var reachableIp: String? = null; private set
    @Volatile var reachableRttMs: Long? = null; private set
    @Volatile var lastSeenMs: Long = 0L; private set
    @Volatile var probeError: String = ""; private set
    @Volatile var statusMessage: String = ""; private set
    @Volatile var errorMessage: String = ""; private set

    @Volatile var activeTransferId: Long = 0L; private set
    @Volatile var activeTransferLabel: String = ""; private set
    @Volatile var activeTransferred: Long = 0L; private set
    @Volatile var activeTotal: Long = 0L; private set
    @Volatile var windowFocused: Boolean = false; private set

    data class Receipt(val label: String, val ok: Boolean, val detail: String)
    val receipts = mutableListOf<Receipt>()
    @Volatile var lastSharedClipText: String? = null

    init {
        ensureChannels()
        reloadPeer()
    }

    fun addObserver(cb: () -> Unit) {
        listeners.add(cb)
    }

    fun removeObserver(cb: () -> Unit) {
        listeners.remove(cb)
    }

    private fun notifyObservers() {
        mainHandler.post {
            for (cb in listeners) cb()
        }
    }

    fun setWindowFocused(focused: Boolean) {
        windowFocused = focused
        if (focused && isSharedClipboardEnabled() && peerJson != null) {
            val pending = store.getPref("pending_clip_apply")
            if (!pending.isNullOrEmpty()) {
                store.setPref("pending_clip_apply", "")
                applyClipboardToSystem(pending)
            }
        }
    }

    fun isSharedClipboardEnabled(): Boolean = store.getPref("shared_clipboard") == "true"

    fun setSharedClipboardEnabled(enabled: Boolean) {
        store.setPref("shared_clipboard", if (enabled) "true" else "false")
        notifyObservers()
    }

    fun getManualPeerIp(): String = store.getPref("manual_peer_ip") ?: ""

    fun setManualPeerIp(ip: String) {
        store.setPref("manual_peer_ip", ip.trim())
        notifyObservers()
    }

    private fun effectiveHintIp(): String {
        val manual = getManualPeerIp()
        if (manual.isNotBlank()) return manual
        return reachableIp ?: (vault.read("peer_ip") ?: "")
    }

    fun reloadPeer() {
        try {
            peerJson = vault.read("peer")
            reachableIp = vault.read("peer_ip")
            if (peerJson != null) {
                val obj = JSONObject(peerJson!!)
                peerName = obj.optString("name", "My PC")
                peerFingerprint = RelayBridge.peerFingerprint(peerJson!!)
            } else {
                peerName = ""
                peerFingerprint = ""
            }
            errorMessage = ""
        } catch (e: Exception) {
            peerJson = null
            errorMessage = "Could not load paired devices: ${e.message}"
        }
        notifyObservers()
    }

    fun identityJson(): String {
        return vault.read("identity") ?: run {
            val name = Build.MODEL.trim().take(24).ifEmpty { "Android phone" }
            val created = RelayBridge.createIdentity(name)
            vault.save("identity", created)
            created
        }
    }

    fun deviceStateLabel(): String {
        if (peerJson == null) return "Not paired"
        val recent = lastSeenMs > 0 && (System.currentTimeMillis() - lastSeenMs) < 45_000L
        if (recent) {
            val transport = NetworkStatus.classifyPeerTransport(context, reachableIp)
            return "Reachable · $transport"
        }
        if (listening) return "Listening · Waiting for peer"
        return "Offline · Listener stopped"
    }

    @Synchronized
    fun ensureListenerStarted() {
        val pj = peerJson ?: return
        if (listenerHandle != 0L) return
        try {
            val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
            if (multicastLock == null) {
                multicastLock = wifi?.createMulticastLock("NexRelay listener")?.apply {
                    setReferenceCounted(false)
                }
            }
            multicastLock?.acquire()
            val id = identityJson()
            listenerHandle = RelayBridge.startListener(id, pj, listenerHandler)
            RelayService.startIfPossible(context)
        } catch (e: Exception) {
            errorMessage = "Could not start receiver: ${e.message}"
            notifyObservers()
        }
    }

    @Synchronized
    fun stopListener() {
        if (listenerHandle != 0L) {
            RelayBridge.stopListener(listenerHandle)
            listenerHandle = 0L
        }
        try {
            if (multicastLock?.isHeld == true) multicastLock?.release()
        } catch (_: Exception) {
        }
        listening = false
        notifyObservers()
    }

    fun probePeer() {
        val pj = peerJson ?: return
        Thread {
            withMulticastLock {
                try {
                    val raw = RelayBridge.probePeer(identityJson(), pj, effectiveHintIp())
                    val obj = JSONObject(raw)
                    val ip = obj.optString("ip")
                    val rtt = obj.optLong("rttMs")
                    if (ip.isNotBlank()) {
                        vault.save("peer_ip", ip)
                        reachableIp = ip
                    }
                    reachableRttMs = rtt
                    lastSeenMs = System.currentTimeMillis()
                    probeError = ""
                } catch (e: Exception) {
                    probeError = e.message ?: "Peer unavailable on local network."
                }
                notifyObservers()
            }
        }.start()
    }

    fun pairWithInvitation(invitationJson: String, onDone: (Result<String>) -> Unit) {
        Thread {
            val res = try {
                val parsed = JSONObject(invitationJson)
                val addr = parsed.optString("address", "")
                val ip = addr.substringBefore(':').takeIf { it.isNotBlank() }
                val approvedPeer = RelayBridge.pair(identityJson(), invitationJson)
                vault.save("peer", approvedPeer)
                if (ip != null) vault.save("peer_ip", ip)
                reloadPeer()
                ensureListenerStarted()
                probePeer()
                Result.success(peerName.ifBlank { "My PC" })
            } catch (e: Exception) {
                Result.failure(e)
            }
            mainHandler.post { onDone(res) }
        }.start()
    }

    fun forgetDevice() {
        stopListener()
        RelayService.stop(context)
        vault.forget("peer")
        vault.forget("peer_ip")
        reachableIp = null
        reachableRttMs = null
        lastSeenMs = 0L
        probeError = ""
        reloadPeer()
        statusMessage = "Device removed from local trust."
        notifyObservers()
    }

    fun cancelActiveTransfer() {
        val tid = activeTransferId
        if (tid != 0L) {
            RelayBridge.cancelTransfer(tid)
        }
    }

    fun sendFiles(uris: List<Uri>, onFinished: ((Boolean, String) -> Unit)? = null) {
        val pj = peerJson ?: run {
            errorMessage = "Pair a PC under Devices first."
            notifyObservers()
            onFinished?.invoke(false, errorMessage)
            return
        }
        val tid = nextTransferId.getAndIncrement()
        activeTransferId = tid
        activeTransferLabel = "Preparing ${uris.size} file(s)…"
        activeTransferred = 0L
        activeTotal = 0L
        errorMessage = ""
        notifyObservers()

        Thread {
            withMulticastLock {
                var allOk = true
                var summary = "Delivered and receipt confirmed."
                try {
                    val idJson = identityJson()
                    val hint = effectiveHintIp()
                    for ((idx, uri) in uris.withIndex()) {
                        val (name, tempFile, size) = stageUriToTemp(uri)
                        try {
                            activeTransferLabel = if (uris.size > 1) {
                                "Sending $name (${idx + 1}/${uris.size})"
                            } else {
                                "Sending $name"
                            }
                            activeTransferred = 0L
                            activeTotal = size
                            notifyObservers()

                            val item = JSONObject().put("kind", "File").put("name", name).toString()
                            val ip = RelayBridge.sendShare(
                                tid, idJson, pj, item, tempFile.absolutePath, hint,
                                object : RelayBridge.TransferCallback {
                                    override fun onProgress(transferred: Long, total: Long) {
                                        activeTransferred = transferred
                                        activeTotal = total
                                        notifyObservers()
                                    }
                                }
                            )
                            if (ip.isNotBlank()) {
                                vault.save("peer_ip", ip)
                                reachableIp = ip
                                lastSeenMs = System.currentTimeMillis()
                            }
                            store.insertInbox(name, peerName, null, "file", "sent", size, "confirmed")
                            synchronized(receipts) {
                                receipts.add(0, Receipt("Sent $name", true, "Confirmed (${formatBytes(size)})"))
                                if (receipts.size > 20) receipts.removeLast()
                            }
                        } finally {
                            tempFile.delete()
                        }
                    }
                    statusMessage = summary
                } catch (e: Exception) {
                    allOk = false
                    summary = e.message ?: "Send failed."
                    errorMessage = summary
                    synchronized(receipts) {
                        receipts.add(0, Receipt(activeTransferLabel, false, summary))
                        if (receipts.size > 20) receipts.removeLast()
                    }
                } finally {
                    if (activeTransferId == tid) {
                        activeTransferId = 0L
                        activeTransferLabel = ""
                    }
                    notifyObservers()
                    mainHandler.post { onFinished?.invoke(allOk, summary) }
                }
            }
        }.start()
    }

    fun sendTextItem(kind: String, text: String, onFinished: ((Boolean, String) -> Unit)? = null) {
        val pj = peerJson ?: run {
            errorMessage = "Pair a PC under Devices first."
            notifyObservers()
            onFinished?.invoke(false, errorMessage)
            return
        }
        val tid = nextTransferId.getAndIncrement()
        activeTransferId = tid
        activeTransferLabel = if (kind == "Clipboard") "Sending clipboard…" else "Sending note / link…"
        activeTransferred = 0L
        activeTotal = 0L
        errorMessage = ""
        notifyObservers()

        Thread {
            withMulticastLock {
                var ok = true
                var detail = "Delivered and receipt confirmed."
                try {
                    val item = JSONObject().put("kind", kind).put("text", text).toString()
                    val ip = RelayBridge.sendShare(
                        tid, identityJson(), pj, item, "", effectiveHintIp(),
                        object : RelayBridge.TransferCallback {
                            override fun onProgress(transferred: Long, total: Long) {}
                        }
                    )
                    if (ip.isNotBlank()) {
                        vault.save("peer_ip", ip)
                        reachableIp = ip
                        lastSeenMs = System.currentTimeMillis()
                    }
                    if (kind == "Clipboard") {
                        lastSharedClipText = text
                        store.insertClipboard("sent", text, peerName)
                        store.insertInbox(text, peerName, null, "clipboard", "sent", text.length.toLong(), "confirmed")
                    } else {
                        store.insertInbox(text, peerName, null, "text", "sent", text.length.toLong(), "confirmed")
                    }
                    synchronized(receipts) {
                        receipts.add(0, Receipt(activeTransferLabel, true, detail))
                        if (receipts.size > 20) receipts.removeLast()
                    }
                    statusMessage = detail
                } catch (e: Exception) {
                    ok = false
                    detail = e.message ?: "Send failed."
                    errorMessage = detail
                    synchronized(receipts) {
                        receipts.add(0, Receipt(activeTransferLabel, false, detail))
                        if (receipts.size > 20) receipts.removeLast()
                    }
                } finally {
                    if (activeTransferId == tid) activeTransferId = 0L
                    notifyObservers()
                    mainHandler.post { onFinished?.invoke(ok, detail) }
                }
            }
        }.start()
    }

    fun sendDownloadHandoff(url: String, filename: String?, bytesDone: Long, totalBytes: Long?, resumable: Boolean) {
        val pj = peerJson ?: run {
            errorMessage = "Pair a PC under Devices first."
            notifyObservers()
            return
        }
        val tid = nextTransferId.getAndIncrement()
        activeTransferId = tid
        activeTransferLabel = "Handing off download…"
        notifyObservers()
        Thread {
            withMulticastLock {
                try {
                    val obj = JSONObject()
                        .put("kind", "DownloadHandoff")
                        .put("url", url)
                        .put("bytes_done", bytesDone)
                        .put("resumable", resumable)
                    if (!filename.isNullOrBlank()) obj.put("filename", filename)
                    else obj.put("filename", JSONObject.NULL)
                    if (totalBytes != null) obj.put("total_bytes", totalBytes)
                    else obj.put("total_bytes", JSONObject.NULL)
                    val ip = RelayBridge.sendShare(
                        tid, identityJson(), pj, obj.toString(), "", effectiveHintIp(),
                        object : RelayBridge.TransferCallback {
                            override fun onProgress(transferred: Long, total: Long) {}
                        }
                    )
                    if (ip.isNotBlank()) {
                        vault.save("peer_ip", ip)
                        reachableIp = ip
                        lastSeenMs = System.currentTimeMillis()
                    }
                    store.insertDownloadHandoff("sent", url, filename, bytesDone, totalBytes, resumable, "handed_off")
                    statusMessage = "Download handed off to $peerName."
                } catch (e: Exception) {
                    errorMessage = e.message ?: "Could not hand off download."
                } finally {
                    if (activeTransferId == tid) activeTransferId = 0L
                    notifyObservers()
                }
            }
        }.start()
    }

    fun sendClipboardNow() {
        val cm = context.getSystemService(ClipboardManager::class.java)
        val text = cm?.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()
        if (text.isNullOrEmpty()) {
            errorMessage = "Clipboard is empty or unreadable right now."
            notifyObservers()
            return
        }
        if (text.toByteArray().size > 65536) {
            errorMessage = "Clipboard text exceeds 64 KiB limit."
            notifyObservers()
            return
        }
        sendTextItem("Clipboard", text)
    }

    fun applyClipboardToSystem(text: String) {
        mainHandler.post {
            try {
                val cm = context.getSystemService(ClipboardManager::class.java)
                cm?.setPrimaryClip(ClipData.newPlainText("NexRelay", text))
                lastSharedClipText = text
            } catch (_: Exception) {
            }
        }
    }

    private fun stageUriToTemp(uri: Uri): Triple<String, File, Long> {
        require(uri.scheme == "content") { "Choose a file from Gallery, Photos, or Files." }
        val rawName = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            ?.map { if (it.isISOControl() || it == '/' || it == '\\') '_' else it }
            ?.joinToString("")
            ?.trim()
            ?.takeIf { it.isNotBlank() && it != "." && it != ".." }
            ?: "Shared file"
        // Preserve full UTF-8 filename up to protocol 255-byte limit.
        var name = rawName
        while (name.toByteArray(Charsets.UTF_8).size > 250) {
            name = name.dropLast(1)
        }
        val tmp = File.createTempFile("share-", ".part", context.cacheDir)
        var total = 0L
        try {
            val input = context.contentResolver.openInputStream(uri)
                ?: throw IllegalStateException("Could not open the selected file.")
            input.use { stream ->
                tmp.outputStream().use { out ->
                    val buffer = ByteArray(65536)
                    while (true) {
                        val n = stream.read(buffer)
                        if (n < 0) break
                        total += n
                        require(total <= 1024L * 1024L * 1024L) { "File exceeds 1 GiB limit." }
                        out.write(buffer, 0, n)
                    }
                }
            }
            return Triple(name, tmp, total)
        } catch (e: Exception) {
            tmp.delete()
            throw e
        }
    }

    private inline fun withMulticastLock(block: () -> Unit) {
        val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
        val lock = wifi?.createMulticastLock("NexRelay transfer")
        lock?.acquire()
        try {
            block()
        } finally {
            try {
                if (lock?.isHeld == true) lock.release()
            } catch (_: Exception) {
            }
        }
    }

    private val listenerHandler = object : RelayBridge.ListenerHandler {
        override fun onListening() {
            listening = true
            notifyObservers()
        }

        override fun onListenerError(message: String) {
            errorMessage = message
            notifyObservers()
        }

        override fun onPeerSeen(remoteIp: String) {
            if (remoteIp.isNotBlank()) {
                vault.save("peer_ip", remoteIp)
                reachableIp = remoteIp
            }
            lastSeenMs = System.currentTimeMillis()
            notifyObservers()
        }

        override fun prepareFileDestination(displayName: String): String {
            return store.prepareDestination(displayName)
        }

        override fun onIncomingFile(displayName: String, savedPath: String, sizeBytes: Long, remoteIp: String) {
            store.insertInbox(displayName, peerName.ifBlank { "My PC" }, savedPath, "file", "received", sizeBytes, "confirmed")
            statusMessage = "Received $displayName (${formatBytes(sizeBytes)})"
            postIncomingNotification("File received", displayName)
            notifyObservers()
        }

        override fun onIncomingText(text: String, remoteIp: String) {
            store.insertInbox(text, peerName.ifBlank { "My PC" }, null, "text", "received", text.length.toLong(), "confirmed")
            statusMessage = "Received note/link from ${peerName.ifBlank { "My PC" }}"
            postIncomingNotification("Note / link received", text.take(120))
            notifyObservers()
        }

        override fun onIncomingClipboard(text: String, remoteIp: String) {
            store.insertClipboard("received", text, peerName.ifBlank { "My PC" })
            store.insertInbox(text, peerName.ifBlank { "My PC" }, null, "clipboard", "received", text.length.toLong(), "confirmed")
            if (isSharedClipboardEnabled()) {
                if (windowFocused) {
                    applyClipboardToSystem(text)
                    statusMessage = "Shared clipboard updated from ${peerName.ifBlank { "My PC" }}."
                } else {
                    store.setPref("pending_clip_apply", text)
                    statusMessage = "Clipboard received (open NexRelay to sync to system clipboard)."
                }
            } else {
                statusMessage = "Clipboard received from ${peerName.ifBlank { "My PC" }}."
            }
            postIncomingNotification("Clipboard received", text.take(120))
            notifyObservers()
        }

        override fun onIncomingDownload(handoffJson: String, remoteIp: String) {
            val obj = JSONObject(handoffJson)
            val url = obj.getString("url")
            val filename = obj.optString("filename").takeIf { it.isNotBlank() && it != "null" }
            val bytesDone = obj.optLong("bytes_done", 0L)
            val totalBytes = if (obj.isNull("total_bytes")) null else obj.optLong("total_bytes")
            val resumable = obj.optBoolean("resumable", false)
            store.insertDownloadHandoff("received", url, filename, bytesDone, totalBytes, resumable, "received_handoff")
            statusMessage = "Download handoff received: ${filename ?: url}"
            postIncomingNotification("Download handed off", filename ?: url)
            notifyObservers()
        }

        override fun listRootsJson(): String = saf.listRootsJson()

        override fun listFolderJson(rootId: String, folderId: String): String = saf.listFolderJson(rootId, folderId)

        override fun stagePullFile(rootId: String, fileId: String): String = saf.stagePullFile(rootId, fileId)
    }

    private fun ensureChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_STATUS, "NexRelay Local Listener", NotificationManager.IMPORTANCE_LOW)
            )
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_INCOMING, "Incoming Transfers", NotificationManager.IMPORTANCE_DEFAULT)
            )
        }
    }

    private fun postIncomingNotification(title: String, body: String) {
        val nm = context.getSystemService(NotificationManager::class.java) ?: return
        val openIntent = PendingIntent.getActivity(
            context,
            0,
            Intent(context, SenderActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val notif = NotificationCompat.Builder(context, CHANNEL_INCOMING)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(body)
            .setAutoCancel(true)
            .setContentIntent(openIntent)
            .build()
        try {
            nm.notify((System.currentTimeMillis() and 0x7fff).toInt(), notif)
        } catch (_: SecurityException) {
        }
    }

    fun formatBytes(bytes: Long): String {
        val b = bytes.coerceAtLeast(0).toDouble()
        return when {
            b >= 1024.0 * 1024.0 * 1024.0 -> String.format("%.2f GB", b / (1024.0 * 1024.0 * 1024.0))
            b >= 1024.0 * 1024.0 -> String.format("%.1f MB", b / (1024.0 * 1024.0))
            b >= 1024.0 -> String.format("%.1f KB", b / 1024.0)
            else -> "$bytes B"
        }
    }
}
