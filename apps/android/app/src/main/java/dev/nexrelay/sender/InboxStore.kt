package dev.nexrelay.sender

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.util.UUID

class InboxStore(private val context: Context) :
    SQLiteOpenHelper(context, "nexrelay.sqlite3", null, 2) {

    data class InboxItem(
        val id: Long,
        val title: String,
        val sender: String,
        val arrived: String,
        val filePath: String?,
        val kind: String,
        val direction: String,
        val sizeBytes: Long?,
        val receipt: String,
        val statusDetail: String? = null
    ) {
        val category: String
            get() {
                if (kind == "clipboard") return "Clipboard"
                if (filePath != null || kind == "file") {
                    val lower = title.lowercase()
                    val ext = lower.substringAfterLast('.', "")
                    val isImage = ext in setOf("png", "jpg", "jpeg", "webp", "gif", "heic", "bmp")
                    return when {
                        isImage && lower.contains("screenshot") -> "Screenshot"
                        isImage -> "Photo"
                        else -> "File"
                    }
                }
                val lower = title.trim().lowercase()
                return if (lower.startsWith("http://") || lower.startsWith("https://")) "Link" else "Note"
            }
    }

    data class ClipboardItem(
        val id: Long,
        val direction: String,
        val text: String,
        val peerName: String,
        val createdAt: String
    )

    data class SyncPairItem(
        val id: Long,
        val phoneRootId: String,
        val phoneFolderName: String,
        val pcFolder: String,
        val direction: String,
        val paused: Boolean,
        val conflictPolicy: String
    )

    data class DownloadHandoffItem(
        val id: Long,
        val direction: String,
        val url: String,
        val filename: String?,
        val bytesDone: Long,
        val totalBytes: Long?,
        val resumable: Boolean,
        val status: String,
        val createdAt: String
    )

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS inbox (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                sender TEXT NOT NULL,
                arrived TEXT NOT NULL DEFAULT (datetime('now','localtime')),
                file_path TEXT,
                kind TEXT NOT NULL DEFAULT 'file',
                direction TEXT NOT NULL DEFAULT 'received',
                size_bytes INTEGER,
                receipt TEXT NOT NULL DEFAULT 'confirmed',
                status_detail TEXT
            )"""
        )
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS clipboard_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                direction TEXT NOT NULL,
                text TEXT NOT NULL,
                peer_name TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            )"""
        )
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS sync_pairs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                phone_root_id TEXT NOT NULL,
                phone_folder_name TEXT NOT NULL,
                pc_folder TEXT NOT NULL,
                direction TEXT NOT NULL,
                paused INTEGER NOT NULL DEFAULT 0,
                conflict_policy TEXT NOT NULL DEFAULT 'Keep newer'
            )"""
        )
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS download_handoffs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                direction TEXT NOT NULL,
                url TEXT NOT NULL,
                filename TEXT,
                bytes_done INTEGER NOT NULL DEFAULT 0,
                total_bytes INTEGER,
                resumable INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'handed_off',
                created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            )"""
        )
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS prefs (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )"""
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) {
            db.execSQL("ALTER TABLE inbox ADD COLUMN status_detail TEXT")
        }
    }

    fun getPref(key: String): String? {
        readableDatabase.rawQuery("SELECT value FROM prefs WHERE key = ?", arrayOf(key)).use { c ->
            return if (c.moveToFirst()) c.getString(0) else null
        }
    }

    fun setPref(key: String, value: String) {
        val cv = ContentValues().apply {
            put("key", key)
            put("value", value)
        }
        writableDatabase.insertWithOnConflict("prefs", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
    }

    fun prepareDestination(displayName: String): String {
        val dir = File(File(context.filesDir, "inbox"), UUID.randomUUID().toString())
        check(dir.mkdirs() || dir.isDirectory) { "Could not create inbox directory." }
        return File(dir, displayName).absolutePath
    }

    fun thumbFileFor(inboxId: Long): File {
        val dir = File(context.filesDir, "thumbs").apply { mkdirs() }
        return File(dir, "$inboxId.jpg")
    }

    fun insertInbox(
        title: String,
        sender: String,
        filePath: String?,
        kind: String,
        direction: String,
        sizeBytes: Long?,
        receipt: String = "confirmed",
        statusDetail: String? = null
    ): Long {
        val cv = ContentValues().apply {
            put("title", title)
            put("sender", sender)
            put("file_path", filePath)
            put("kind", kind)
            put("direction", direction)
            if (sizeBytes != null) put("size_bytes", sizeBytes) else putNull("size_bytes")
            put("receipt", receipt)
            if (statusDetail != null) put("status_detail", statusDetail) else putNull("status_detail")
        }
        return writableDatabase.insert("inbox", null, cv)
    }

    fun updateInboxReceipt(id: Long, receipt: String, statusDetail: String? = null) {
        if (id <= 0L) return
        val cv = ContentValues().apply {
            put("receipt", receipt)
            if (statusDetail != null) put("status_detail", statusDetail) else putNull("status_detail")
        }
        writableDatabase.update("inbox", cv, "id = ?", arrayOf(id.toString()))
    }

    fun updateInboxFileInfo(id: Long, title: String, sizeBytes: Long) {
        if (id <= 0L) return
        val cv = ContentValues().apply {
            put("title", title)
            put("size_bytes", sizeBytes)
        }
        writableDatabase.update("inbox", cv, "id = ?", arrayOf(id.toString()))
    }

    fun markStaleSendingAsFailed() {
        val cv = ContentValues().apply {
            put("receipt", "failed")
            put("status_detail", "Transfer interrupted before completion.")
        }
        writableDatabase.update("inbox", cv, "receipt IN (?, ?)", arrayOf("sending", "awaiting_confirmation"))
    }

    fun listInbox(): List<InboxItem> {
        val out = mutableListOf<InboxItem>()
        readableDatabase.rawQuery(
            "SELECT id, title, sender, arrived, file_path, kind, direction, size_bytes, receipt, status_detail FROM inbox ORDER BY id DESC LIMIT 200",
            null
        ).use { c ->
            while (c.moveToNext()) {
                out.add(
                    InboxItem(
                        id = c.getLong(0),
                        title = c.getString(1),
                        sender = c.getString(2),
                        arrived = c.getString(3),
                        filePath = c.getString(4),
                        kind = c.getString(5),
                        direction = c.getString(6),
                        sizeBytes = if (c.isNull(7)) null else c.getLong(7),
                        receipt = c.getString(8),
                        statusDetail = c.getString(9)
                    )
                )
            }
        }
        return out
    }

    fun insertClipboard(direction: String, text: String, peerName: String) {
        val cv = ContentValues().apply {
            put("direction", direction)
            put("text", text)
            put("peer_name", peerName)
        }
        writableDatabase.insert("clipboard_history", null, cv)
    }

    fun listClipboard(): List<ClipboardItem> {
        val out = mutableListOf<ClipboardItem>()
        readableDatabase.rawQuery(
            "SELECT id, direction, text, peer_name, created_at FROM clipboard_history ORDER BY id DESC LIMIT 100",
            null
        ).use { c ->
            while (c.moveToNext()) {
                out.add(ClipboardItem(c.getLong(0), c.getString(1), c.getString(2), c.getString(3), c.getString(4)))
            }
        }
        return out
    }

    fun insertSyncPair(
        phoneRootId: String,
        phoneFolderName: String,
        pcFolder: String,
        direction: String,
        conflictPolicy: String
    ) {
        val cv = ContentValues().apply {
            put("phone_root_id", phoneRootId)
            put("phone_folder_name", phoneFolderName)
            put("pc_folder", pcFolder)
            put("direction", direction)
            put("conflict_policy", conflictPolicy)
        }
        writableDatabase.insert("sync_pairs", null, cv)
    }

    fun listSyncPairs(): List<SyncPairItem> {
        val out = mutableListOf<SyncPairItem>()
        readableDatabase.rawQuery(
            "SELECT id, phone_root_id, phone_folder_name, pc_folder, direction, paused, conflict_policy FROM sync_pairs ORDER BY id DESC",
            null
        ).use { c ->
            while (c.moveToNext()) {
                out.add(
                    SyncPairItem(
                        c.getLong(0),
                        c.getString(1),
                        c.getString(2),
                        c.getString(3),
                        c.getString(4),
                        c.getInt(5) != 0,
                        c.getString(6)
                    )
                )
            }
        }
        return out
    }

    fun setSyncPairPaused(id: Long, paused: Boolean) {
        val cv = ContentValues().apply { put("paused", if (paused) 1 else 0) }
        writableDatabase.update("sync_pairs", cv, "id = ?", arrayOf(id.toString()))
    }

    fun deleteSyncPair(id: Long) {
        writableDatabase.delete("sync_pairs", "id = ?", arrayOf(id.toString()))
    }

    fun insertDownloadHandoff(
        direction: String,
        url: String,
        filename: String?,
        bytesDone: Long,
        totalBytes: Long?,
        resumable: Boolean,
        status: String
    ) {
        val cv = ContentValues().apply {
            put("direction", direction)
            put("url", url)
            put("filename", filename)
            put("bytes_done", bytesDone)
            if (totalBytes != null) put("total_bytes", totalBytes) else putNull("total_bytes")
            put("resumable", if (resumable) 1 else 0)
            put("status", status)
        }
        writableDatabase.insert("download_handoffs", null, cv)
    }

    fun listDownloadHandoffs(): List<DownloadHandoffItem> {
        val out = mutableListOf<DownloadHandoffItem>()
        readableDatabase.rawQuery(
            "SELECT id, direction, url, filename, bytes_done, total_bytes, resumable, status, created_at FROM download_handoffs ORDER BY id DESC LIMIT 100",
            null
        ).use { c ->
            while (c.moveToNext()) {
                out.add(
                    DownloadHandoffItem(
                        id = c.getLong(0),
                        direction = c.getString(1),
                        url = c.getString(2),
                        filename = c.getString(3),
                        bytesDone = c.getLong(4),
                        totalBytes = if (c.isNull(5)) null else c.getLong(5),
                        resumable = c.getInt(6) != 0,
                        status = c.getString(7),
                        createdAt = c.getString(8)
                    )
                )
            }
        }
        return out
    }

    fun exportToDownloads(sourcePath: String, displayName: String, mimeType: String): String {
        val source = File(sourcePath)
        require(source.exists()) { "Received file is no longer in app storage." }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, displayName)
                put(MediaStore.Downloads.MIME_TYPE, mimeType)
                put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/NexRelay")
            }
            val uri = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: throw IllegalStateException("Could not create entry in Downloads.")
            context.contentResolver.openOutputStream(uri)?.use { out ->
                source.inputStream().use { it.copyTo(out) }
            } ?: throw IllegalStateException("Could not write to Downloads.")
            return "Saved to Downloads/NexRelay/$displayName"
        } else {
            @Suppress("DEPRECATION")
            val downloads = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
            val targetDir = File(downloads, "NexRelay").apply { mkdirs() }
            var candidate = File(targetDir, displayName)
            if (candidate.exists()) {
                candidate = File(targetDir, "${System.currentTimeMillis()}-$displayName")
            }
            source.copyTo(candidate, overwrite = false)
            return "Saved to ${candidate.absolutePath}"
        }
    }
}
