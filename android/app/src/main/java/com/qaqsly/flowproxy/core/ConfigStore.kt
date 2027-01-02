package com.qaqsly.flowproxy.core

import android.content.Context
import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.ProfileItem
import com.qaqsly.flowproxy.model.ProxyMode
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.SecureRandom
import java.security.cert.X509Certificate
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

class ConfigStore(private val context: Context) {
    private val dataDir: File = File(context.filesDir, "flowproxy").apply { mkdirs() }
    private val profilesDir: File = File(dataDir, "profiles").apply { mkdirs() }
    private val settingsFile: File = File(dataDir, "settings.json")
    val runtimeConfigFile: File = File(dataDir, "runtime_config.yaml")
    val coreWorkDir: File = dataDir
    val usageFile: File = File(context.noBackupFilesDir, "usage.json")

    fun loadSettings(): AppSettings {
        if (!settingsFile.exists()) return AppSettings()
        return try {
            val j = JSONObject(settingsFile.readText())
            val profiles = mutableListOf<ProfileItem>()
            val pArr = j.optJSONArray("profiles") ?: JSONArray()
            for (i in 0 until pArr.length()) {
                val o = pArr.getJSONObject(i)
                profiles.add(
                    ProfileItem(
                        id = o.getString("id"),
                        name = o.getString("name"),
                        url = o.getString("url"),
                        filePath = o.getString("filePath"),
                        updatedAt = o.optString("updatedAt", ""),
                        usedBytes = if (o.has("usedBytes") && !o.isNull("usedBytes")) o.getLong("usedBytes") else null,
                        totalBytes = if (o.has("totalBytes") && !o.isNull("totalBytes")) o.getLong("totalBytes") else null,
                        expireTimestamp = if (o.has("expireTimestamp") && !o.isNull("expireTimestamp")) o.getLong("expireTimestamp") else null,
                        autoUpdateHours = o.optInt("autoUpdateHours", 24),
                        updatedTimestamp = o.optLong("updatedTimestamp", 0L)
                    )
                )
            }
            val pkgs = mutableSetOf<String>()
            val pkgArr = j.optJSONArray("excludedPackages") ?: JSONArray()
            for (i in 0 until pkgArr.length()) pkgs.add(pkgArr.getString(i))

            val modeStr = j.optString("proxyMode", "rule")
            val mode = ProxyMode.entries.firstOrNull { it.mihomoValue == modeStr } ?: ProxyMode.RULE

            val defaults = AppSettings()
            AppSettings(
                darkMode = j.optBoolean("darkMode", false),
                dynamicColor = j.optBoolean("dynamicColor", true),
                mixedPort = j.optInt("mixedPort", defaults.mixedPort),
                controllerPort = j.optInt("controllerPort", defaults.controllerPort),
                proxyMode = mode,
                userAgent = j.optString("userAgent", ""),
                verifyTls = j.optBoolean("verifyTls", true),
                activeProfileId = j.optString("activeProfileId", "").ifEmpty { null },
                excludedPackages = pkgs,
                domainRules = DomainCodec.read(j, "excludedDomains"),
                whitelist = j.optBoolean("whitelist"),
                scenes = SceneCodec.read(j),
                profiles = profiles
            )
        } catch (_: Exception) {
            AppSettings()
        }
    }

    fun saveSettings(s: AppSettings) {
        val j = JSONObject().apply {
            put("darkMode", s.darkMode)
            put("dynamicColor", s.dynamicColor)
            put("mixedPort", s.mixedPort)
            put("controllerPort", s.controllerPort)
            put("proxyMode", s.proxyMode.mihomoValue)
            put("userAgent", s.userAgent)
            put("verifyTls", s.verifyTls)
            put("activeProfileId", s.activeProfileId ?: "")
            put("excludedPackages", JSONArray(s.excludedPackages.toList()))
            put("domain_rules", DomainCodec.write(s.domainRules))
            put("whitelist", s.whitelist)
            put("mobile_scenes", SceneCodec.write(s.scenes))
            val pArr = JSONArray()
            for (p in s.profiles) {
                pArr.put(JSONObject().apply {
                    put("id", p.id)
                    put("name", p.name)
                    put("url", p.url)
                    put("filePath", p.filePath)
                    put("updatedAt", p.updatedAt)
                    if (p.usedBytes != null) put("usedBytes", p.usedBytes)
                    if (p.totalBytes != null) put("totalBytes", p.totalBytes)
                    if (p.expireTimestamp != null) put("expireTimestamp", p.expireTimestamp)
                    put("autoUpdateHours", p.autoUpdateHours)
                    put("updatedTimestamp", p.updatedTimestamp)
                })
            }
            put("profiles", pArr)
        }
        atomicWrite(settingsFile, j.toString(2))
    }

    private fun buildSubClient(verifyTls: Boolean): OkHttpClient {
        val builder = OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(20, TimeUnit.SECONDS)
        if (!verifyTls) {
            val trustAll = object : X509TrustManager {
                override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) {}
                override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {}
                override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            }
            val sc = SSLContext.getInstance("TLS")
            sc.init(null, arrayOf<TrustManager>(trustAll), SecureRandom())
            builder.sslSocketFactory(sc.socketFactory, trustAll)
            builder.hostnameVerifier { _, _ -> true }
        }
        return builder.build()
    }

    private fun parseUserInfo(hdr: String?): Triple<Long?, Long?, Long?> {
        if (hdr.isNullOrBlank()) return Triple(null, null, null)
        var up = 0L
        var down = 0L
        var hasUsage = false
        var total: Long? = null
        var expire: Long? = null
        hdr.split(";").forEach { part ->
            val kv = part.trim().split("=", limit = 2)
            if (kv.size == 2) {
                val k = kv[0].trim().lowercase()
                val v = kv[1].trim().toLongOrNull()
                if (v != null) {
                    when (k) {
                        "upload" -> { up = v; hasUsage = true }
                        "download" -> { down = v; hasUsage = true }
                        "total" -> total = v
                        "expire" -> if (v > 0) expire = v
                    }
                }
            }
        }
        return Triple(if (hasUsage) up + down else null, total, expire)
    }

    fun downloadSubscription(name: String, url: String, settings: AppSettings): ProfileItem {
        val cleanUrl = url.trim()
        require(cleanUrl.isNotEmpty()) { "订阅链接不能为空" }
        val ua = settings.userAgent.trim().ifEmpty { "clash-verge/v2.0.0 mihomo/1.19" }
        val req = Request.Builder().url(cleanUrl).header("User-Agent", ua).build()
        buildSubClient(settings.verifyTls).newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("下载订阅失败: HTTP ${resp.code}")
            val body = resp.body?.string() ?: throw IllegalStateException("订阅内容为空")
            val (used, total, expire) = parseUserInfo(resp.header("subscription-userinfo"))
            val id = UUID.randomUUID().toString()
            val outFile = File(profilesDir, "$id.yaml")
            replaceProfile(outFile, body, settings)
            val nowMs = System.currentTimeMillis()
            val now = SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.getDefault()).format(Date(nowMs))
            return ProfileItem(
                id = id,
                name = name.trim().ifEmpty { "订阅 $now" },
                url = cleanUrl,
                filePath = outFile.absolutePath,
                updatedAt = now,
                usedBytes = used,
                totalBytes = total,
                expireTimestamp = expire,
                autoUpdateHours = 24,
                updatedTimestamp = nowMs / 1000L
            )
        }
    }

    fun refreshSubscription(profile: ProfileItem, settings: AppSettings): ProfileItem {
        val ua = settings.userAgent.trim().ifEmpty { "clash-verge/v2.0.0 mihomo/1.19" }
        val req = Request.Builder().url(profile.url).header("User-Agent", ua).build()
        buildSubClient(settings.verifyTls).newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("更新失败: HTTP ${resp.code}")
            val body = resp.body?.string() ?: throw IllegalStateException("订阅内容为空")
            val (used, total, expire) = parseUserInfo(resp.header("subscription-userinfo"))
            replaceProfile(File(profile.filePath), body, settings)
            val nowMs = System.currentTimeMillis()
            val now = SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.getDefault()).format(Date(nowMs))
            return profile.copy(
                updatedAt = now,
                usedBytes = used ?: profile.usedBytes,
                totalBytes = total ?: profile.totalBytes,
                expireTimestamp = expire ?: profile.expireTimestamp,
                updatedTimestamp = nowMs / 1000L
            )
        }
    }


    private fun validate(raw: String, settings: AppSettings) {
        val rendered = RuntimeConfig.render(raw, settings)
        MihomoCore.ensureBundledGeoData(context, this)
        val temp = File.createTempFile("validate-", ".yaml", coreWorkDir)
        try {
            temp.writeText(rendered.yaml)
            val process = ProcessBuilder(
                MihomoCore.coreBinary(context).absolutePath, "-t",
                "-d", coreWorkDir.absolutePath, "-f", temp.absolutePath
            ).redirectErrorStream(true).redirectOutput(File("/dev/null")).start()
            try {
                check(process.waitFor(20, TimeUnit.SECONDS)) { "订阅校验超时，原配置已保留" }
                check(process.exitValue() == 0) { "内核未通过订阅校验，原配置已保留" }
            } finally {
                if (process.isAlive) process.destroyForcibly()
            }
        } finally {
            temp.delete()
        }
    }

    @Synchronized
    private fun replaceProfile(file: File, raw: String, settings: AppSettings) {
        validate(raw, settings)
        if (file.isFile) {
            val previous = file.readText()
            if (raw == previous) return
            atomicWrite(File(file.path + ".previous"), previous)
        }
        atomicWrite(file, raw)
    }

    @Synchronized
    fun restorePrevious(profile: ProfileItem, settings: AppSettings): ProfileItem {
        val file = File(profile.filePath)
        val previous = File(file.path + ".previous")
        check(previous.isFile) { "没有可恢复的历史订阅" }
        replaceProfile(file, previous.readText(), settings)
        return profile.copy(
            updatedAt = "已恢复上一版",
            updatedTimestamp = System.currentTimeMillis() / 1000L,
            autoUpdateHours = 0
        )
    }

    /**
     * 生成可供 mihomo 加载的 runtime_config.yaml：
     * 清理冲突端口与 secret，注入 mixed-port、external-controller、mode 和域名排除规则。
     */
    internal fun preview(settings: AppSettings): RenderedConfig {
        val active = settings.profiles.firstOrNull { it.id == settings.activeProfileId }
        val raw = if (active != null) {
            File(active.filePath).readText()
        } else {
            """
            proxies: []
            proxy-groups:
              - name: Proxy
                type: select
                proxies:
                  - DIRECT
            rules:
              - MATCH,DIRECT
            """.trimIndent()
        }
        return RuntimeConfig.render(raw, settings)
    }

    fun generateRuntimeConfig(settings: AppSettings): File {
        atomicWrite(runtimeConfigFile, preview(settings).yaml)
        return runtimeConfigFile
    }
}

internal fun atomicWrite(target: File, content: String) {
    val tmp = File.createTempFile("flowproxy-", ".tmp", target.parentFile)
    try {
        tmp.writeText(content)
        Files.move(tmp.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE,
            StandardCopyOption.REPLACE_EXISTING)
    } finally {
        tmp.delete()
    }
}
