package dev.nexrelay.sender

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

class SafVault(private val context: Context) {
    data class GrantedRoot(
        val id: String,
        val name: String,
        val uri: Uri
    )

    fun grantTree(uri: Uri) {
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION
        context.contentResolver.takePersistableUriPermission(uri, flags)
    }

    fun revokeTree(uriString: String) {
        val uri = Uri.parse(uriString)
        try {
            context.contentResolver.releasePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION
            )
        } catch (_: SecurityException) {
        }
    }

    fun listRoots(): List<GrantedRoot> {
        val perms = context.contentResolver.persistedUriPermissions
        val out = mutableListOf<GrantedRoot>()
        for (p in perms) {
            if (!p.isReadPermission) continue
            val uri = p.uri
            if (!DocumentsContract.isTreeUri(uri)) continue
            val docId = try {
                DocumentsContract.getTreeDocumentId(uri)
            } catch (_: Exception) {
                continue
            }
            val docUri = DocumentsContract.buildDocumentUriUsingTree(uri, docId)
            val name = queryDisplayName(docUri) ?: docId.substringAfterLast(':').ifEmpty { "Granted folder" }
            out.add(GrantedRoot(uri.toString(), name, uri))
        }
        return out
    }

    fun listRootsJson(): String {
        val arr = JSONArray()
        for (r in listRoots()) {
            arr.put(JSONObject().put("id", r.id).put("name", r.name))
        }
        return arr.toString()
    }

    fun listFolderJson(rootId: String, folderId: String): String {
        val root = listRoots().firstOrNull { it.id == rootId }
            ?: throw SecurityException("Folder access was revoked or not granted.")
        val parentDocId = folderId.ifBlank { DocumentsContract.getTreeDocumentId(root.uri) }
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(root.uri, parentDocId)
        val entries = JSONArray()
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED
        )
        context.contentResolver.query(childrenUri, projection, null, null, null)?.use { c ->
            val idxId = c.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val idxName = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val idxMime = c.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
            val idxSize = c.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
            val idxMod = c.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
            while (c.moveToNext()) {
                val id = if (idxId >= 0) c.getString(idxId) else continue
                val name = if (idxName >= 0) c.getString(idxName) ?: "Unnamed" else "Unnamed"
                val mime = if (idxMime >= 0) c.getString(idxMime) ?: "" else ""
                val isDir = mime == DocumentsContract.Document.MIME_TYPE_DIR
                val size = if (idxSize >= 0 && !c.isNull(idxSize)) c.getLong(idxSize) else 0L
                val mod = if (idxMod >= 0 && !c.isNull(idxMod)) c.getLong(idxMod) else null
                val obj = JSONObject()
                    .put("id", id)
                    .put("name", name)
                    .put("is_dir", isDir)
                    .put("size", size)
                if (mod != null) obj.put("modified_ms", mod)
                entries.put(obj)
            }
        }
        return JSONObject()
            .put("root_id", rootId)
            .put("folder_id", if (folderId.isBlank()) JSONObject.NULL else folderId)
            .put("entries", entries)
            .toString()
    }

    fun stagePullFile(rootId: String, fileId: String): String {
        val root = listRoots().firstOrNull { it.id == rootId }
            ?: throw SecurityException("Folder access was revoked or not granted.")
        val docUri = DocumentsContract.buildDocumentUriUsingTree(root.uri, fileId)
        val tmp = File.createTempFile("pull-", ".part", context.cacheDir)
        try {
            val input = context.contentResolver.openInputStream(docUri)
                ?: throw IllegalStateException("Could not open requested file.")
            input.use { stream ->
                tmp.outputStream().use { out ->
                    val buf = ByteArray(65536)
                    var total = 0L
                    while (true) {
                        val n = stream.read(buf)
                        if (n < 0) break
                        total += n
                        require(total <= 1024L * 1024L * 1024L) { "File exceeds 1 GiB limit." }
                        out.write(buf, 0, n)
                    }
                }
            }
            return tmp.absolutePath
        } catch (e: Exception) {
            tmp.delete()
            throw e
        }
    }

    private fun queryDisplayName(uri: Uri): String? {
        return try {
            context.contentResolver.query(
                uri,
                arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
                null,
                null,
                null
            )?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
        } catch (_: Exception) {
            null
        }
    }
}
