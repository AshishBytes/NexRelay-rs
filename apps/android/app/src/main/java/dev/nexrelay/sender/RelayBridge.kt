package dev.nexrelay.sender

object RelayBridge {
    init {
        System.loadLibrary("nexrelay_android")
    }

    interface TransferCallback {
        fun onProgress(transferred: Long, total: Long)
    }

    interface ListenerHandler {
        fun onListening()
        fun onListenerError(message: String)
        fun onPeerSeen(remoteIp: String)
        fun prepareFileDestination(displayName: String): String
        fun onIncomingFile(displayName: String, savedPath: String, sizeBytes: Long, remoteIp: String)
        fun onIncomingText(text: String, remoteIp: String)
        fun onIncomingClipboard(text: String, remoteIp: String)
        fun onIncomingDownload(handoffJson: String, remoteIp: String)
        fun listRootsJson(): String
        fun listFolderJson(rootId: String, folderId: String): String
        fun stagePullFile(rootId: String, fileId: String): String
    }

    external fun createIdentity(name: String): String
    external fun peerFingerprint(peerJson: String): String
    external fun pair(identityJson: String, invitationJson: String): String
    external fun probePeer(identityJson: String, peerJson: String, hintIp: String): String
    external fun sendShare(
        transferId: Long,
        identityJson: String,
        peerJson: String,
        itemJson: String,
        sourcePath: String,
        hintIp: String,
        callback: TransferCallback
    ): String
    external fun cancelTransfer(transferId: Long)
    external fun startListener(identityJson: String, peerJson: String, handler: ListenerHandler): Long
    external fun stopListener(handle: Long)
}
