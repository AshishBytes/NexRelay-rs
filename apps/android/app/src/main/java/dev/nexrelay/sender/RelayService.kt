package dev.nexrelay.sender

import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat

class RelayService : Service() {
    companion object {
        private const val NOTIF_ID = 1001
        private const val ACTION_STOP = "dev.nexrelay.sender.STOP_LISTENER"

        fun startIfPossible(context: Context) {
            val intent = Intent(context, RelayService::class.java)
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    context.startForegroundService(intent)
                } else {
                    context.startService(intent)
                }
            } catch (_: Exception) {
            }
        }

        fun stop(context: Context) {
            try {
                context.stopService(Intent(context, RelayService::class.java))
            } catch (_: Exception) {
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            (application as NexRelayApp).engine.stopListener()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }

        val engine = (application as NexRelayApp).engine
        if (engine.peerJson == null) {
            stopSelf()
            return START_NOT_STICKY
        }

        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, SenderActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val stopIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, RelayService::class.java).apply { action = ACTION_STOP },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val notif = NotificationCompat.Builder(this, RelayEngine.CHANNEL_STATUS)
            .setSmallIcon(android.R.drawable.stat_sys_upload_done)
            .setContentTitle("NexRelay · ${engine.peerName.ifBlank { "My PC" }}")
            .setContentText("Ready for offline local transfers on hotspot or Wi-Fi")
            .setOngoing(true)
            .setContentIntent(openIntent)
            .addAction(0, "Stop", stopIntent)
            .build()
        try {
            startForeground(NOTIF_ID, notif)
        } catch (_: Exception) {
        }
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
