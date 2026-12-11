package dev.nexrelay.sender

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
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
    @Volatile var errorMessage: String = ""; private set

    @Volatile var activeTransferId: Long = 0L; private set
    @Volatile var activeTransferLabel: String = ""; private set
    @Volatile var activeTransferred: Long = 0L; private set
    @Volatile var activeTotal: Long = 0L; private set
    @Volatile var windowFocused: Boolean = false; private set

    @Volatile var lastSharedClipText: String? = null
    private val retryFileUris = java.util.concurrent.ConcurrentHashMap<Long, Uri>()
    private val retryDownloadPayloads = java.util.concurrent.ConcurrentHashMap<Long, RetryDownload>()

    private data class RetryDownload(
        val url: String,
        val filename: String?,
        val bytesDone: Long,
        val totalBytes: Long?,
        val resumable: Boolean
    )

    init {
        ensureChannels()
        store.markStaleSendingAsFailed()
        reloadPeer()
    }

    fun clearError() {
        if (errorMessage.isNotEmpty()) {
            errorMessage = ""
            notifyObservers()
        }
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
        notifyObservers()
    }

    fun cancelActiveTransfer() {
        val tid = activeTransferId
        if (tid != 0L) {
            RelayBridge.cancelTransfer(tid)
        }
    }

    fun sendFiles(
        uris: List<Uri>,
        overrideNames: List<String>? = null,
        existingRowIds: List<Long>? = null,
        onFinished: ((Boolean, String) -> Unit)? = null
    ) {
        if (uris.isEmpty()) return
        val pj = peerJson ?: run {
            errorMessage = "Pair a PC under Devices first."
            notifyObservers()
            onFinished?.invoke(false, errorMessage)
            return
        }
        val targetPeer = peerName.ifBlank { "My PC" }
        val rowIds = if (existingRowIds != null && existingRowIds.size == uris.size) {
            existingRowIds.also { ids ->
                for ((i, rid) in ids.withIndex()) {
                    retryFileUris[rid] = uris[i]
                    store.updateInboxReceipt(rid, "sending", null)
                }
            }
        } else {
            uris.mapIndexed { idx, uri ->
                val (metaName, approxSize) = queryUriMeta(uri)
                val displayName = overrideNames?.getOrNull(idx)?.takeIf { it.isNotBlank() } ?: metaName
                val rid = store.insertInbox(displayName, targetPeer, null, "file", "sent", approxSize, "sending")
                retryFileUris[rid] = uri
                rid
            }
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
                var currentIdx = 0
                try {
                    val idJson = identityJson()
                    val hint = effectiveHintIp()
                    for ((idx, uri) in uris.withIndex()) {
                        currentIdx = idx
                        val rowId = rowIds[idx]
                        val (metaName, tempFile, size) = stageUriToTemp(uri)
                        val name = overrideNames?.getOrNull(idx)?.takeIf { it.isNotBlank() } ?: metaName
                        store.updateInboxFileInfo(rowId, name, size)
                        saveImageThumbnailIfApplicable(rowId, name, tempFile)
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
                            var markedAwaiting = false
                            val ip = RelayBridge.sendShare(
                                tid, idJson, pj, item, tempFile.absolutePath, hint,
                                object : RelayBridge.TransferCallback {
                                    override fun onProgress(transferred: Long, total: Long) {
                                        activeTransferred = transferred
                                        activeTotal = total
                                        if (total > 0L && transferred >= total && !markedAwaiting) {
                                            markedAwaiting = true
                                            store.updateInboxReceipt(rowId, "awaiting_confirmation", null)
                                        }
                                        notifyObservers()
                                    }
                                }
                            )
                            if (ip.isNotBlank()) {
                                vault.save("peer_ip", ip)
                                reachableIp = ip
                                lastSeenMs = System.currentTimeMillis()
                            }
                            retryFileUris.remove(rowId)
                            store.updateInboxReceipt(rowId, "delivered", null)
                            notifyObservers()
                        } finally {
                            tempFile.delete()
                        }
                    }
                } catch (e: Exception) {
                    allOk = false
                    summary = e.message ?: "Connection lost."
                    for (i in currentIdx until rowIds.size) {
                        store.updateInboxReceipt(rowIds[i], "failed", summary)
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

    fun sendTextItem(
        kind: String,
        text: String,
        existingRowId: Long? = null,
        onFinished: ((Boolean, String) -> Unit)? = null
    ) {
        val pj = peerJson ?: run {
            errorMessage = "Pair a PC under Devices first."
            notifyObservers()
            onFinished?.invoke(false, errorMessage)
            return
        }
        val targetPeer = peerName.ifBlank { "My PC" }
        val inboxKind = if (kind == "Clipboard") "clipboard" else "text"
        val rowId = if (existingRowId != null && existingRowId > 0L) {
            store.updateInboxReceipt(existingRowId, "sending", null)
            existingRowId
        } else {
            store.insertInbox(text, targetPeer, null, inboxKind, "sent", text.length.toLong(), "sending")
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
                        store.insertClipboard("sent", text, targetPeer)
                    }
                    store.updateInboxReceipt(rowId, "delivered", null)
                } catch (e: Exception) {
                    ok = false
                    detail = e.message ?: "Connection lost."
                    store.updateInboxReceipt(rowId, "failed", detail)
                    if (kind == "Clipboard") {
                        errorMessage = detail
                    }
                } finally {
                    if (activeTransferId == tid) {
                        activeTransferId = 0L
                        activeTransferLabel = ""
                    }
                    notifyObservers()
                    mainHandler.post { onFinished?.invoke(ok, detail) }
                }
            }
        }.start()
    }

    fun canRetryItem(item: InboxStore.InboxItem): Boolean {
        if (item.direction != "sent" || item.receipt != "failed") return false
        if (item.kind == "file") return retryFileUris.containsKey(item.id)
        return item.title.isNotBlank()
    }

    fun retryFailedItem(item: InboxStore.InboxItem, onFinished: ((Boolean, String) -> Unit)? = null) {
        if (item.kind == "file") {
            val uri = retryFileUris[item.id]
            if (uri != null) {
                sendFiles(listOf(uri), overrideNames = listOf(item.title), existingRowIds = listOf(item.id), onFinished = onFinished)
            } else {
                errorMessage = "Original file selection expired. Attach the file again."
                notifyObservers()
            }
            return
        }
        val dl = retryDownloadPayloads[item.id]
        if (dl != null) {
            retryDownloadPayloads.remove(item.id)
            sendDownloadHandoff(dl.url, dl.filename, dl.bytesDone, dl.totalBytes, dl.resumable, onFinished)
            return
        }
        val shareKind = if (item.kind == "clipboard") "Clipboard" else "Text"
        sendTextItem(shareKind, item.title, existingRowId = item.id, onFinished = onFinished)
    }

    fun sendDownloadHandoff(
        url: String,
        filename: String?,
        bytesDone: Long,
        totalBytes: Long?,
        resumable: Boolean,
        onFinished: ((Boolean, String) -> Unit)? = null
    ) {
        val pj = peerJson ?: run {
            errorMessage = "Pair a PC under Devices first."
            notifyObservers()
            onFinished?.invoke(false, errorMessage)
            return
        }
        val targetPeer = peerName.ifBlank { "My PC" }
        val rowId = store.insertInbox(url, targetPeer, null, "text", "sent", url.length.toLong(), "sending")
        val tid = nextTransferId.getAndIncrement()
        activeTransferId = tid
        activeTransferLabel = "Sending download link…"
        errorMessage = ""
        notifyObservers()
        Thread {
            withMulticastLock {
                var ok = true
                var detail = "Download link sent to $targetPeer."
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
                    store.updateInboxReceipt(rowId, "delivered", null)
                } catch (e: Exception) {
                    ok = false
                    detail = e.message ?: "Could not send download link."
                    errorMessage = detail
                    store.updateInboxReceipt(rowId, "failed", detail)
                } finally {
                    if (activeTransferId == tid) {
                        activeTransferId = 0L
                        activeTransferLabel = ""
                    }
                    notifyObservers()
                    mainHandler.post { onFinished?.invoke(ok, detail) }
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

    private fun queryUriMeta(uri: Uri): Pair<String, Long?> {
        var name = "Shared file"
        var size: Long? = null
        try {
            context.contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
                null,
                null,
                null
            )?.use { c ->
                if (c.moveToFirst()) {
                    val nameIdx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    val sizeIdx = c.getColumnIndex(OpenableColumns.SIZE)
                    if (nameIdx >= 0) {
                        val raw = c.getString(nameIdx)
                            ?.map { if (it.isISOControl() || it == '/' || it == '\\') '_' else it }
                            ?.joinToString("")
                            ?.trim()
                            ?.takeIf { it.isNotBlank() && it != "." && it != ".." }
                        if (raw != null) name = raw
                    }
                    if (sizeIdx >= 0 && !c.isNull(sizeIdx)) {
                        size = c.getLong(sizeIdx)
                    }
                }
            }
        } catch (_: Exception) {
        }
        return name to size
    }

    private fun saveImageThumbnailIfApplicable(rowId: Long, fileName: String, file: File) {
        val ext = fileName.substringAfterLast('.', "").lowercase()
        if (ext !in setOf("png", "jpg", "jpeg", "webp", "gif", "heic", "bmp")) return
        try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.absolutePath, bounds)
            val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
            val sample = if (maxDim > 256) (maxDim / 192).coerceAtLeast(1) else 1
            val opts = BitmapFactory.Options().apply { inSampleSize = sample }
            val bmp = BitmapFactory.decodeFile(file.absolutePath, opts) ?: return
            try {
                store.thumbFileFor(rowId).outputStream().use { out ->
                    bmp.compress(Bitmap.CompressFormat.JPEG, 82, out)
                }
            } finally {
                bmp.recycle()
            }
        } catch (_: Exception) {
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
            store.insertInbox(displayName, peerName.ifBlank { "My PC" }, savedPath, "file", "received", sizeBytes, "delivered")
            postIncomingNotification("File received", displayName)
            notifyObservers()
        }

        override fun onIncomingText(text: String, remoteIp: String) {
            store.insertInbox(text, peerName.ifBlank { "My PC" }, null, "text", "received", text.length.toLong(), "delivered")
            postIncomingNotification("Note / link received", text.take(120))
            notifyObservers()
        }

        override fun onIncomingClipboard(text: String, remoteIp: String) {
            store.insertClipboard("received", text, peerName.ifBlank { "My PC" })
            store.insertInbox(text, peerName.ifBlank { "My PC" }, null, "clipboard", "received", text.length.toLong(), "delivered")
            if (isSharedClipboardEnabled()) {
                if (windowFocused) {
                    applyClipboardToSystem(text)
                } else {
                    store.setPref("pending_clip_apply", text)
                }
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
            val targetPeer = peerName.ifBlank { "My PC" }
            store.insertDownloadHandoff("received", url, filename, bytesDone, totalBytes, resumable, "received_handoff")
            store.insertInbox(url, targetPeer, null, "text", "received", url.length.toLong(), "delivered")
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
