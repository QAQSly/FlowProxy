package com.qaqsly.flowproxy.core

import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.MobileScene
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.net.Proxy
import java.util.concurrent.TimeUnit

data class SyncResult(
    val updatedSettings: AppSettings,
    val addedProfiles: Int,
    val addedDomains: Int,
    val skipped: Int,
    val failed: Int,
    val blocked: Int
) {
    val message: String get() = buildString {
        append("新增 $addedProfiles 个订阅，$addedDomains 条规则")
        if (skipped > 0) append(" · 跳过 $skipped 项桌面专属配置")
        if (failed > 0) append(" · $failed 个订阅下载失败")
        if (blocked > 0) append(" · $blocked 条规则找不到目标，暂时拒绝连接")
        if (updatedSettings.whitelist) append(" · 白名单模式")
        append(" · 重启 VPN 生效")
    }
}

object SyncManager {
    private val lanClient = OkHttpClient.Builder()
        .proxy(Proxy.NO_PROXY)
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(10, TimeUnit.SECONDS)
        .build()

    fun exportJson(settings: AppSettings): String {
        val root = JSONObject().apply {
            put("version", 2)
            val pArr = JSONArray()
            for (p in settings.profiles) {
                pArr.put(JSONObject().apply {
                    put("name", p.name)
                    put("url", p.url)
                    put("auto_update_hours", p.autoUpdateHours)
                })
            }
            put("profiles", pArr)
            put("excluded_packages", JSONArray(settings.excludedPackages.toList()))
            put("exclusion_mode", if (settings.whitelist) "whitelist" else "blacklist")
            put("domain_rules", DomainCodec.write(settings.domainRules))
            put("mobile_scenes", SceneCodec.write(settings.scenes.filterNot { it.name == MobileScene.PREVIOUS }))
            val direct = settings.domainRules.filter {
                it.enabled && it.kind == "domain_suffix" &&
                    (it.target == "DIRECT" || (!settings.whitelist && it.target.isBlank()))
            }
            put("excluded_domains", JSONArray(direct.map { it.pattern }))
            put("user_agent", settings.userAgent)
            put("verify_tls", settings.verifyTls)
        }
        return root.toString(2)
    }

    fun fetchFromLanUrl(url: String): String {
        val clean = url.trim()
        require(clean.startsWith("http://") || clean.startsWith("https://")) {
            "无效的同步链接"
        }
        val req = Request.Builder().url(clean).get().build()
        lanClient.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("拉取同步配置失败: HTTP ${resp.code}")
            return resp.body?.string() ?: throw IllegalStateException("同步数据为空")
        }
    }

    internal fun mergeRules(root: JSONObject, current: AppSettings): AppSettings {
        val version = root.optInt("version", 1)
        require(version in 1..2) { "备份版本不受支持" }
        val incoming = DomainCodec.read(root)
        val packages = current.excludedPackages.toMutableSet()
        root.optJSONArray("excluded_packages")?.let { entries ->
            for (i in 0 until entries.length()) {
                val pkg = entries.getString(i).trim()
                if (pkg.isNotBlank()) packages.add(pkg)
            }
        }
        val whitelist = when (root.optString("exclusion_mode", "")) {
            "whitelist" -> true
            "blacklist" -> false
            "" -> current.whitelist
            else -> error("备份中的分流模式不受支持")
        }
        // 同类型同匹配条件仅保留一条，避免旧版直连规则覆盖自定义目标。
        val priority = if (root.has("domain_rules")) incoming + current.domainRules else current.domainRules + incoming
        val combined = priority.distinctBy { it.kind to it.pattern.lowercase() }
        val scenes = SceneCodec.read(root).filterNot { it.name == MobileScene.PREVIOUS }
        return current.copy(
            userAgent = root.optString("user_agent").trim().ifBlank { current.userAgent },
            excludedPackages = packages,
            whitelist = whitelist,
            scenes = (current.scenes + scenes).distinctBy { it.name.lowercase() },
            domainRules = combined
        )
    }

    fun applyPayload(rawJson: String, current: AppSettings, store: ConfigStore): SyncResult {
        val root = JSONObject(rawJson)
        val tempSettings = mergeRules(root, current)
        val skipped = listOf("app_rules", "smart_groups", "scenes").sumOf { root.optJSONArray(it)?.length() ?: 0 }
        var failed = 0
        val existingUrls = current.profiles.map { it.url.trim() }.toMutableSet()
        val profiles = current.profiles.toMutableList()
        var activeId = current.activeProfileId
        var addedProfiles = 0

        val pArr = root.optJSONArray("profiles") ?: JSONArray()
        for (i in 0 until pArr.length()) {
            val o = pArr.optJSONObject(i) ?: continue
            val name = o.optString("name", "")
            val url = o.optString("url", "").trim()
            val hours = o.optInt("auto_update_hours", 24)
            if (url.isNotEmpty() && url !in existingUrls) {
                runCatching {
                    store.downloadSubscription(name, url, tempSettings).copy(autoUpdateHours = hours)
                }.onSuccess { item ->
                    existingUrls.add(url)
                    profiles.add(0, item)
                    if (activeId == null) activeId = item.id
                    addedProfiles++
                }.onFailure { failed++ }
            }
        }

        val updated = tempSettings.copy(profiles = profiles, activeProfileId = activeId)
        return SyncResult(
            updatedSettings = updated,
            addedProfiles = addedProfiles,
            addedDomains = updated.domainRules.size - current.domainRules.size,
            skipped = skipped,
            failed = failed,
            blocked = store.preview(updated).unavailable.size
        )
    }
}
