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
import hev.htproxy.TProxyService
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

/**
 * 原生 Android VpnService：
 * 1. 前台服务保活
 * 2. 启动内置 mihomo 内核（离线自带 country.mmdb，秒开控制端口与 SOCKS5/HTTP 混合端口）
 * 3. 通过 Builder.addRoute("0.0.0.0", 0) 接管全机流量，并交给 hev-socks5-tunnel (TProxyService)
 *    零拷贝转发到 mihomo 的 127.0.0.1:mixedPort（完整支持 TCP + UDP + DNS）
 * 4. 通过 Builder.addDisallowedApplication(pkg) 实现系统底层真·应用排除
 */
class FlowVpnService : VpnService() {
    private var vpnInterface: ParcelFileDescriptor? = null
    private val worker = Executors.newSingleThreadScheduledExecutor()
    private var sampler: ScheduledFuture<*>? = null
    private var session: UsageSession? = null

    private fun recordTraffic() {
        val active = session ?: return
        if (MihomoCore.isProcessAlive()) {
            // 读取失败时保留基线，下一次成功取样会补上本次差值。
            runCatching { active.sample(MihomoCore.traffic(active.port)) }
        }
    }

    companion object {
        const val ACTION_START = "com.qaqsly.flowproxy.ACTION_START"
        const val ACTION_STOP = "com.qaqsly.flowproxy.ACTION_STOP"
        private const val CHANNEL_ID = "flowproxy_vpn"
        private const val NOTIF_ID = 1001

        @Volatile
        var isRunning: Boolean = false
            private set

        @Volatile
        var lastError: String? = null
            private set
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            worker.execute { stopVpnInternal(stopServiceSelf = true) }
            return START_NOT_STICKY
        }
        createNotificationChannel()
        startForeground(NOTIF_ID, buildNotification("FlowProxy 正在启动..."))
        worker.execute { startVpnInternal() }
        return START_STICKY
    }

    private fun startVpnInternal() {
        // 先彻底清理上一次可能残留的 TUN 与内核进程，防止二次启动端口冲突
        stopVpnInternal(stopServiceSelf = false)
        Thread.sleep(200)
        lastError = null

        val store = ConfigStore(this)
        val settings = store.loadSettings()

        try {
            MihomoCore.start(this, store, settings)
        } catch (e: Exception) {
            lastError = e.message ?: "启动 mihomo 内核失败"
            stopVpnInternal(stopServiceSelf = true)
            return
        }

        // 等待 mihomo 端口就绪（最多 6 秒）
        var ready = false
        for (i in 0 until 30) {
            if (MihomoCore.fetchSnapshot(settings.controllerPort).running) {
                ready = true
                break
            }
            if (!MihomoCore.isProcessAlive()) {
                lastError = MihomoCore.readLastLogLine(store) ?: "mihomo 进程异常退出"
                stopVpnInternal(stopServiceSelf = true)
                return
            }
            Thread.sleep(200)
        }
        if (!ready) {
            lastError = MihomoCore.readLastLogLine(store) ?: "内核控制端口响应超时"
            stopVpnInternal(stopServiceSelf = true)
            return
        }

        val builder = Builder()
            .setSession("FlowProxy")
            .setMtu(8500)
            .addAddress("198.18.0.1", 30)
            .addRoute("0.0.0.0", 0)
            .addDnsServer("8.8.8.8")
            .addDnsServer("223.5.5.5")

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            builder.setHttpProxy(ProxyInfo.buildDirectProxy("127.0.0.1", settings.mixedPort))
        }

        try {
            builder.addDisallowedApplication(packageName)
        } catch (_: Exception) {
        }

        for (pkg in settings.excludedPackages) {
            try {
                builder.addDisallowedApplication(pkg)
            } catch (_: Exception) {
            }
        }

        val pfd = builder.establish()
        if (pfd == null) {
            lastError = "创建系统 VPN 接口失败，请重新授予 VPN 权限"
            stopVpnInternal(stopServiceSelf = true)
            return
        }
        vpnInterface = pfd

        val tproxyCfg = File(store.coreWorkDir, "tproxy.yaml")
        tproxyCfg.writeText(
            """
            tunnel:
              mtu: 8500
            socks5:
              port: ${settings.mixedPort}
              address: 127.0.0.1
              udp: 'udp'
            misc:
              task-stack-size: 81920
            """.trimIndent()
        )
        try {
            TProxyService.TProxyStartService(tproxyCfg.absolutePath, pfd.fd)
            isRunning = true
            session = runCatching { UsageSession(store.usageFile, settings.controllerPort) }.getOrNull()
            if (session != null) {
                sampler = worker.scheduleWithFixedDelay(::recordTraffic, 60, 60, TimeUnit.SECONDS)
            }
            val nm = getSystemService(NotificationManager::class.java)
            nm.notify(NOTIF_ID, buildNotification("FlowProxy 代理服务运行中"))
        } catch (e: Exception) {
            lastError = "启动 TUN 转发失败: ${e.message}"
            stopVpnInternal(stopServiceSelf = true)
        }
    }

    private fun stopVpnInternal(stopServiceSelf: Boolean) {
        sampler?.cancel(false)
        sampler = null
        if (android.os.Looper.myLooper() != android.os.Looper.getMainLooper()) recordTraffic()
        session = null
        isRunning = false
        try {
            if (TProxyService.TProxyIsRunning()) {
                TProxyService.TProxyStopService()
            }
        } catch (_: Exception) {
        }
        MihomoCore.stop()
        try {
            vpnInterface?.close()
        } catch (_: Exception) {
        } finally {
            vpnInterface = null
        }
        if (stopServiceSelf) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
    }

    override fun onRevoke() {
        worker.execute { stopVpnInternal(stopServiceSelf = true) }
        super.onRevoke()
    }

    override fun onDestroy() {
        stopVpnInternal(stopServiceSelf = false)
        worker.shutdownNow()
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
