package com.qaqsly.flowproxy.core

import android.content.Context
import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.ProxyGroup
import com.qaqsly.flowproxy.model.ProxyMode
import com.qaqsly.flowproxy.model.ProxyNode
import com.qaqsly.flowproxy.model.RuntimeSnapshot
import com.qaqsly.flowproxy.model.SiteStatus
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.io.File
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URLEncoder
import java.util.concurrent.TimeUnit

object MihomoCore {
    @Volatile
    private var process: Process? = null

    private val localClient: OkHttpClient = OkHttpClient.Builder()
        .proxy(Proxy.NO_PROXY)
        .connectTimeout(2, TimeUnit.SECONDS)
        .readTimeout(4, TimeUnit.SECONDS)
        .build()

    private val delayClient: OkHttpClient = OkHttpClient.Builder()
        .proxy(Proxy.NO_PROXY)
        .connectTimeout(3, TimeUnit.SECONDS)
        .readTimeout(6, TimeUnit.SECONDS)
        .build()

    private val jsonMedia = "application/json; charset=utf-8".toMediaType()

    fun coreBinary(context: Context): File =
        File(context.applicationInfo.nativeLibraryDir, "libmihomo.so")

    @Synchronized
    fun ensureBundledGeoData(context: Context, store: ConfigStore) {
        val mmdb = File(store.coreWorkDir, "country.mmdb")
        if (mmdb.exists() && mmdb.length() > 100_000) return
        try {
            context.assets.open("country.mmdb").use { input ->
                val tmp = File(store.coreWorkDir, "country.mmdb.tmp")
                tmp.outputStream().use { out -> input.copyTo(out) }
                tmp.renameTo(mmdb)
            }
        } catch (_: Exception) {
        }
    }

    fun readLastLogLine(store: ConfigStore): String? {
        val f = File(store.coreWorkDir, "core.log")
        if (!f.exists()) return null
        return try {
            f.readLines().lastOrNull { it.isNotBlank() }?.trim()
        } catch (_: Exception) {
            null
        }
    }

    fun readDiagnosticLog(context: Context, store: ConfigStore): String {
        val sb = StringBuilder()
        sb.appendLine("=== FlowProxy Android Diagnostic (v${AppUpdater.CURRENT_VERSION}) ===")
        sb.appendLine("ABI: ${android.os.Build.SUPPORTED_ABIS.joinToString()}")
        sb.appendLine("SDK: ${android.os.Build.VERSION.SDK_INT}")
        val bin = coreBinary(context)
        sb.appendLine("libmihomo.so: exists=${bin.exists()}, canExec=${bin.canExecute()}, size=${if (bin.exists()) bin.length() else 0}")
        val mmdb = File(store.coreWorkDir, "country.mmdb")
        sb.appendLine("country.mmdb: exists=${mmdb.exists()}, size=${if (mmdb.exists()) mmdb.length() else 0}")
        sb.appendLine("vpnRunning=${FlowVpnService.isRunning}, processAlive=${isProcessAlive()}")
        sb.appendLine("lastError=${FlowVpnService.lastError ?: "none"}")
        sb.appendLine("--- core.log (last 60 lines) ---")
        val logFile = File(store.coreWorkDir, "core.log")
        if (logFile.exists()) {
            try {
                logFile.readLines().takeLast(60).forEach { sb.appendLine(it) }
            } catch (e: Exception) {
                sb.appendLine("read core.log error: ${e.message}")
            }
        } else {
            sb.appendLine("(core.log does not exist)")
        }
        return sb.toString()
    }

    fun start(context: Context, store: ConfigStore, settings: AppSettings) {
        stop()
        ensureBundledGeoData(context, store)
        val bin = coreBinary(context)
        if (!bin.exists()) {
            throw IllegalStateException("未找到内置内核 libmihomo.so（请使用正式打包 APK 安装）")
        }
        val cfg = store.generateRuntimeConfig(settings)
        val logFile = File(store.coreWorkDir, "core.log")
        val pb = ProcessBuilder(
            bin.absolutePath,
            "-d", store.coreWorkDir.absolutePath,
            "-f", cfg.absolutePath
        ).redirectErrorStream(true).redirectOutput(logFile)
        process = pb.start()
    }

    @Synchronized
    fun stop() {
        val p = process
        process = null
        if (p != null) {
            try {
                p.destroy()
                if (!p.waitFor(600, TimeUnit.MILLISECONDS)) {
                    p.destroyForcibly()
                    p.waitFor(600, TimeUnit.MILLISECONDS)
                }
            } catch (_: Exception) {
                try {
                    p.destroyForcibly()
                } catch (_: Exception) {
                }
            }
        }
    }

    fun isProcessAlive(): Boolean = process?.isAlive == true

    internal fun traffic(port: Int): Traffic {
        val req = Request.Builder().url("http://127.0.0.1:$port/connections").build()
        localClient.newCall(req).execute().use { response ->
            check(response.isSuccessful)
            val obj = JSONObject(response.body?.string() ?: "{}")
            return Traffic(obj.getLong("uploadTotal"), obj.getLong("downloadTotal"))
        }
    }

    internal fun traces(port: Int): List<RouteTrace> {
        val req = Request.Builder().url("http://127.0.0.1:$port/connections").build()
        localClient.newCall(req).execute().use { response ->
            check(response.isSuccessful)
            val obj = JSONObject(response.body?.string() ?: "{}")
            return obj.optJSONArray("connections")?.let(::readTraces).orEmpty()
        }
    }

    fun reloadConfig(store: ConfigStore, settings: AppSettings) {
        val cfg = store.generateRuntimeConfig(settings)
        val body = JSONObject().put("path", cfg.absolutePath).toString().toRequestBody(jsonMedia)
        val req = Request.Builder()
            .url("http://127.0.0.1:${settings.controllerPort}/configs?force=true")
            .put(body)
            .build()
        localClient.newCall(req).execute().use { check(it.isSuccessful) { "控制接口请求失败 (HTTP ${it.code})" } }
    }

    fun setMode(controllerPort: Int, mode: ProxyMode) {
        val body = JSONObject().put("mode", mode.mihomoValue).toString().toRequestBody(jsonMedia)
        val req = Request.Builder()
            .url("http://127.0.0.1:$controllerPort/configs")
            .patch(body)
            .build()
        localClient.newCall(req).execute().use { check(it.isSuccessful) { "控制接口请求失败 (HTTP ${it.code})" } }
    }

    fun selectProxy(controllerPort: Int, group: String, node: String) {
        val enc = URLEncoder.encode(group, "UTF-8").replace("+", "%20")
        val body = JSONObject().put("name", node).toString().toRequestBody(jsonMedia)
        val req = Request.Builder()
            .url("http://127.0.0.1:$controllerPort/proxies/$enc")
            .put(body)
            .build()
        localClient.newCall(req).execute().use { check(it.isSuccessful) { "控制接口请求失败 (HTTP ${it.code})" } }
        if (!group.equals("GLOBAL", ignoreCase = true)) {
            runCatching {
                val gReq = Request.Builder()
                    .url("http://127.0.0.1:$controllerPort/proxies/GLOBAL")
                    .put(body)
                    .build()
                localClient.newCall(gReq).execute().use {}
            }
        }
    }

    fun testNodeDelay(controllerPort: Int, node: String): Int? {
        val enc = URLEncoder.encode(node, "UTF-8").replace("+", "%20")
        val req = Request.Builder()
            .url("http://127.0.0.1:$controllerPort/proxies/$enc/delay?timeout=5000&url=http://www.gstatic.com/generate_204")
            .get()
            .build()
        return try {
            delayClient.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return null
                val j = JSONObject(resp.body?.string() ?: return null)
                j.optInt("delay", 0).takeIf { it > 0 }
            }
        } catch (_: Exception) {
            null
        }
    }

    fun fetchSnapshot(controllerPort: Int): RuntimeSnapshot {
        val version = try {
            val req = Request.Builder().url("http://127.0.0.1:$controllerPort/version").get().build()
            localClient.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return RuntimeSnapshot(running = false)
                JSONObject(resp.body?.string() ?: "{}").optString("version", "mihomo")
            }
        } catch (_: Exception) {
            return RuntimeSnapshot(running = false)
        }

        val groups = mutableListOf<ProxyGroup>()
        val nodes = mutableMapOf<String, ProxyNode>()
        try {
            val req = Request.Builder().url("http://127.0.0.1:$controllerPort/proxies").get().build()
            localClient.newCall(req).execute().use { resp ->
                val root = JSONObject(resp.body?.string() ?: "{}")
                val map = root.optJSONObject("proxies") ?: JSONObject()
                val keys = map.keys()
                while (keys.hasNext()) {
                    val name = keys.next()
                    val item = map.optJSONObject(name) ?: continue
                    val type = item.optString("type", "Proxy")
                    val hist = item.optJSONArray("history")
                    val delay = if (hist != null && hist.length() > 0) {
                        hist.getJSONObject(hist.length() - 1).optInt("delay", 0).takeIf { it > 0 }
                    } else null
                    val history = hist?.let { arr ->
                        (maxOf(0, arr.length() - 9) until arr.length()).map {
                            arr.optJSONObject(it)?.optInt("delay", 0) ?: 0
                        }
                    }.orEmpty()
                    nodes[name] = ProxyNode(name, type, delay, history)

                    val allArr = item.optJSONArray("all")
                    if (allArr != null && name != "GLOBAL") {
                        val all = mutableListOf<String>()
                        for (i in 0 until allArr.length()) all.add(allArr.getString(i))
                        groups.add(ProxyGroup(name, type, item.optString("now", ""), all))
                    }
                }
            }
        } catch (_: Exception) {
        }

        groups.sortWith(compareByDescending<ProxyGroup> { it.type.equals("Selector", true) }.thenBy { it.name })

        var activeConns = 0
        var upTotal = 0L
        var downTotal = 0L
        try {
            val req = Request.Builder().url("http://127.0.0.1:$controllerPort/connections").get().build()
            localClient.newCall(req).execute().use { resp ->
                val j = JSONObject(resp.body?.string() ?: "{}")
                upTotal = j.optLong("uploadTotal", 0L)
                downTotal = j.optLong("downloadTotal", 0L)
                activeConns = j.optJSONArray("connections")?.length() ?: 0
            }
        } catch (_: Exception) {
        }

        return RuntimeSnapshot(
            running = true,
            version = version,
            groups = groups,
            nodes = nodes,
            activeConnections = activeConns,
            uploadTotal = upTotal,
            downloadTotal = downTotal
        )
    }

    fun checkSite(proxyPort: Int, useProxy: Boolean, site: SiteStatus): SiteStatus {
        val builder = OkHttpClient.Builder()
            .connectTimeout(5, TimeUnit.SECONDS)
            .readTimeout(5, TimeUnit.SECONDS)
        if (useProxy) {
            builder.proxy(Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", proxyPort)))
        } else {
            builder.proxy(Proxy.NO_PROXY)
        }
        val start = System.nanoTime()
        return try {
            val req = Request.Builder().url(site.url).get().build()
            builder.build().newCall(req).execute().use { resp ->
                val ms = ((System.nanoTime() - start) / 1_000_000).toInt()
                site.copy(ok = resp.isSuccessful, latencyMs = ms, detail = httpResult(resp.code))
            }
        } catch (e: Exception) {
            val reason = when (e) {
                is java.net.UnknownHostException -> "DNS 失败"
                is java.net.SocketTimeoutException -> "超时"
                is javax.net.ssl.SSLException -> "TLS 失败"
                else -> "不可达"
            }
            site.copy(ok = false, latencyMs = null, detail = reason)
        }
    }
}
