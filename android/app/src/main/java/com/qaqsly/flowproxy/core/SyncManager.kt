package com.qaqsly.flowproxy.core

import com.qaqsly.flowproxy.model.AppSettings
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.net.Proxy
import java.util.concurrent.TimeUnit

data class SyncResult(
    val updatedSettings: AppSettings,
    val addedProfiles: Int,
    val addedDomains: Int
)

object SyncManager {
    private val lanClient = OkHttpClient.Builder()
        .proxy(Proxy.NO_PROXY)
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(10, TimeUnit.SECONDS)
        .build()

    fun exportJson(settings: AppSettings): String {
        val root = JSONObject().apply {
            put("version", 1)
            val pArr = JSONArray()
            for (p in settings.profiles) {
                pArr.put(JSONObject().apply {
                    put("name", p.name)
                    put("url", p.url)
                    put("auto_update_hours", p.autoUpdateHours)
                })
            }
            put("profiles", pArr)
            put("excluded_domains", JSONArray(settings.excludedDomains))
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

    fun applyPayload(rawJson: String, current: AppSettings, store: ConfigStore): SyncResult {
        val root = JSONObject(rawJson)
        val ua = root.optString("user_agent", "").ifBlank { current.userAgent }
        val verifyTls = root.optBoolean("verify_tls", current.verifyTls)

        val domains = current.excludedDomains.toMutableList()
        var addedDomains = 0
        val domArr = root.optJSONArray("excluded_domains") ?: JSONArray()
        for (i in 0 until domArr.length()) {
            val d = domArr.optString(i, "").trim().lowercase()
            if (d.isNotEmpty() && domains.none { it.equals(d, ignoreCase = true) }) {
                domains.add(d)
                addedDomains++
            }
        }

        val tempSettings = current.copy(
            userAgent = ua,
            verifyTls = verifyTls,
            excludedDomains = domains
        )

        val existingUrls = current.profiles.map { it.url.trim() }.toSet()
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
                    profiles.add(0, item)
                    if (activeId == null) activeId = item.id
                    addedProfiles++
                }
            }
        }

        return SyncResult(
            updatedSettings = tempSettings.copy(
                profiles = profiles,
                activeProfileId = activeId
            ),
            addedProfiles = addedProfiles,
            addedDomains = addedDomains
        )
    }
}
