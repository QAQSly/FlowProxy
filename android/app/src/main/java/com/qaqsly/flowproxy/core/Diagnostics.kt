package com.qaqsly.flowproxy.core

import android.content.Context
import com.qaqsly.flowproxy.model.AppSettings
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import org.json.JSONArray

internal data class RouteTrace(val host: String, val rule: String, val outbound: String)

internal fun readTraces(connections: JSONArray): List<RouteTrace> {
    val traces = mutableListOf<RouteTrace>()
    for (index in 0 until connections.length()) {
        val item = connections.optJSONObject(index) ?: continue
        val meta = item.optJSONObject("metadata") ?: continue
        val host = meta.optString("host").ifBlank { meta.optString("destinationIP") }
        if (host.isBlank()) continue
        val chain = item.optJSONArray("chains") ?: continue
        val outbound = (chain.length() - 1 downTo 0).joinToString(" → ") { chain.optString(it) }
        val rule = listOf(item.optString("rule"), item.optString("rulePayload"))
            .filter { it.isNotBlank() }.joinToString(" · ")
        val trace = RouteTrace(host, rule, outbound)
        if (trace !in traces) traces.add(trace)
        if (traces.size >= 20) break
    }
    return traces
}

internal fun checkNetwork(context: Context, store: ConfigStore, settings: AppSettings): List<String> {
    val up = MihomoCore.isProcessAlive()
    val mixed = runCatching {
        Socket().use { it.connect(InetSocketAddress("127.0.0.1", settings.mixedPort), 800) }
    }.isSuccess
    val controller = MihomoCore.fetchSnapshot(settings.controllerPort).running
    val geo = listOf("Country.mmdb", "country.mmdb").any { File(store.coreWorkDir, it).length() > 100_000 }
    val preview = runCatching { store.preview(settings) }.getOrNull()
    return buildList {
        add(when {
            !MihomoCore.coreBinary(context).canExecute() -> "内核不可用，请重新安装官方 APK"
            !up -> "内核未运行，启动 VPN 后可测试代理"
            !FlowVpnService.isRunning -> "内核运行中，VPN 服务尚未就绪"
            else -> "内核与 VPN 服务运行中"
        })
        add(when {
            up && mixed -> "混合端口 ${settings.mixedPort} 可连接"
            !up && mixed -> "混合端口 ${settings.mixedPort} 已被占用"
            up -> "混合端口 ${settings.mixedPort} 无响应，请重启 VPN"
            else -> "混合端口 ${settings.mixedPort} 未监听"
        })
        add(when {
            controller && up -> "控制端口 ${settings.controllerPort} 正常"
            controller -> "控制端口 ${settings.controllerPort} 由其他内核占用"
            up -> "控制端口 ${settings.controllerPort} 未响应"
            else -> "控制端口 ${settings.controllerPort} 未启用"
        })
        add(if (geo) "已找到本地 GeoIP 数据库" else "GeoIP 尚未解压，启动 VPN 时自动准备")
        add(when {
            preview == null -> "配置无法读取，请检查订阅或恢复上一版"
            preview.unavailable.isNotEmpty() ->
                "${preview.unavailable.size} 条域名规则出口缺失，已临时拒绝连接。请在分流页调整目标。"
            settings.activeProfileId == null -> "未选择订阅，请先在订阅页导入配置"
            else -> "订阅可读取，域名规则出口可用"
        })
    }
}

internal fun httpResult(code: Int): String? = when (code) {
    in 200..299 -> null
    401 -> "需登录"
    403 -> "受限"
    429 -> "限流"
    else -> "HTTP $code"
}

internal fun rankDelay(history: List<Int>, current: Int): Double {
    val samples = history.takeLast(9) + current
    val good = samples.filter { it > 0 }
    if (current <= 0) return Double.POSITIVE_INFINITY
    val mean = good.average()
    val jitter = good.map { kotlin.math.abs(it - mean) }.average()
    val failures = (samples.size - good.size).toDouble() / samples.size
    return mean + 0.5 * jitter + 1000 * failures
}

private val linkPattern = Regex("""(?i)https?://[^\s"']+""")

internal fun diagnosticTail(file: File): List<String> {
    val (truncated, content) = java.io.RandomAccessFile(file, "r").use { input ->
        val size = input.length()
        val bytes = ByteArray(minOf(size, 64L * 1024L).toInt())
        input.seek(size - bytes.size)
        input.readFully(bytes)
        (size > bytes.size) to bytes.toString(Charsets.UTF_8)
    }
    return content.lineSequence()
        .drop(if (truncated) 1 else 0)
        .filter { it.isNotBlank() }
        .toList().takeLast(60)
        .map { linkPattern.replace(it, "[链接已隐藏]") }
}
