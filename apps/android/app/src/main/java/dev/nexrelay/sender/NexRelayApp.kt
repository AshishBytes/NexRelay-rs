package dev.nexrelay.sender

import android.app.Application

class NexRelayApp : Application() {
    lateinit var engine: RelayEngine
        private set

    override fun onCreate() {
        super.onCreate()
        engine = RelayEngine(this)
        if (engine.peerJson != null) {
            engine.ensureListenerStarted()
            engine.probePeer()
        }
    }
}
