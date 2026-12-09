package dev.nexrelay.sender

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import java.net.Inet4Address
import java.net.NetworkInterface

object NetworkStatus {
    data class LocalNetInfo(
        val ipv4Addresses: List<String>,
        val hotspotLikely: Boolean,
        val wifiConnected: Boolean
    )

    fun inspect(context: Context): LocalNetInfo {
        val ips = mutableListOf<String>()
        var hotspotLikely = false
        try {
            val ifaces = NetworkInterface.getNetworkInterfaces()
            while (ifaces != null && ifaces.hasMoreElements()) {
                val iface = ifaces.nextElement()
                if (!iface.isUp || iface.isLoopback) continue
                val name = iface.name.lowercase()
                val addrs = iface.inetAddresses
                while (addrs.hasMoreElements()) {
                    val addr = addrs.nextElement()
                    if (addr is Inet4Address && !addr.isLoopbackAddress) {
                        val host = addr.hostAddress ?: continue
                        ips.add("$host (${iface.name})")
                        if (name.startsWith("ap") || name.startsWith("swlan") || name.contains("wlan1") ||
                            host.startsWith("192.168.43.") || host.startsWith("192.168.137.")
                        ) {
                            hotspotLikely = true
                        }
                    }
                }
            }
        } catch (_: Exception) {
        }

        val cm = context.getSystemService(ConnectivityManager::class.java)
        val caps = cm?.getNetworkCapabilities(cm.activeNetwork)
        val wifiConnected = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        return LocalNetInfo(ips, hotspotLikely, wifiConnected)
    }

    fun classifyPeerTransport(context: Context, peerIp: String?): String {
        val info = inspect(context)
        if (peerIp != null && (peerIp.startsWith("192.168.43.") || peerIp.startsWith("192.168.137."))) {
            return "Hotspot"
        }
        if (info.hotspotLikely) return "Hotspot"
        if (info.wifiConnected) return "Local Wi-Fi"
        return "Local network"
    }
}
