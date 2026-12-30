package com.qaqsly.flowproxy.core

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.net.ProxyInfo
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import com.qaqsly.flowproxy.MainActivity

/**
 * 原生 Android VpnService：
 * 1. 前台服务保活（通知栏显示运行状态）
 * 2. 通过 Builder.addDisallowedApplication(pkg) 实现系统底层真·应用排除
 * 3. 启动内置 mihomo 内核并通过 Android 10+ setHttpProxy 接管代理流量
 */
class FlowVpnService : VpnService() {
    private var vpnInterface: ParcelFileDescriptor? = null

    companion object {
        const val ACTION_START = "com.qaqsly.flowproxy.ACTION_START"
        const val ACTION_STOP = "com.qaqsly.flowproxy.ACTION_STOP"
        private const val CHANNEL_ID = "flowproxy_vpn"
        private const val NOTIF_ID = 1001

        @Volatile
        var isRunning: Boolean = false
            private set
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopVpn()
            return START_NOT_STICKY
        }
        startVpn()
        return START_STICKY
    }

    private fun startVpn() {
        createNotificationChannel()
        startForeground(NOTIF_ID, buildNotification("FlowProxy 代理服务运行中"))

        val store = ConfigStore(this)
        val settings = store.loadSettings()

        try {
            MihomoCore.start(this, store, settings)
        } catch (_: Exception) {
        }

        val builder = Builder()
            .setSession("FlowProxy")
            .setMtu(1500)
            .addAddress("10.0.0.2", 30)
            .addDnsServer("223.5.5.5")
            .addDnsServer("8.8.8.8")

        // Android 10+ 原生将 VPN 网络的 HTTP/HTTPS 代理指向本地 mihomo mixed-port
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            builder.setHttpProxy(ProxyInfo.buildDirectProxy("127.0.0.1", settings.mixedPort))
        }

        // 排除自身防止流量回环
        try {
            builder.addDisallowedApplication(packageName)
        } catch (_: Exception) {
        }

        // 核心功能：系统底层按包名排除用户勾选的所有应用（完全绕过代理）
        for (pkg in settings.excludedPackages) {
            try {
                builder.addDisallowedApplication(pkg)
            } catch (_: Exception) {
            }
        }

        vpnInterface?.close()
        vpnInterface = builder.establish()
        isRunning = vpnInterface != null
    }

    private fun stopVpn() {
        isRunning = false
        MihomoCore.stop()
        try {
            vpnInterface?.close()
        } catch (_: Exception) {
        } finally {
            vpnInterface = null
        }
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onRevoke() {
        stopVpn()
        super.onRevoke()
    }

    override fun onDestroy() {
        stopVpn()
        super.onDestroy()
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(
                CHANNEL_ID,
                "FlowProxy 代理服务",
                NotificationManager.IMPORTANCE_LOW
            )
            nm.createNotificationChannel(ch)
        }
    }

    private fun buildNotification(text: String): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("FlowProxy")
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_lock_lock)
            .setContentIntent(openIntent)
            .setOngoing(true)
            .build()
    }
}
