package com.qaqsly.flowproxy.model

import android.graphics.drawable.Drawable

enum class ProxyMode(val mihomoValue: String, val label: String) {
    RULE("rule", "规则模式"),
    GLOBAL("global", "全局模式"),
    DIRECT("direct", "直连模式")
}

data class ProfileItem(
    val id: String,
    val name: String,
    val url: String,
    val filePath: String,
    val updatedAt: String,
    val usedBytes: Long? = null,
    val totalBytes: Long? = null,
    val expireTimestamp: Long? = null,
    val autoUpdateHours: Int = 24,
    val updatedTimestamp: Long = 0L
)

data class InstalledAppInfo(
    val packageName: String,
    val appName: String,
    val isSystem: Boolean,
    val icon: Drawable? = null
)

data class ProxyNode(
    val name: String,
    val type: String,
    val delayMs: Int? = null
)

data class ProxyGroup(
    val name: String,
    val type: String,
    val now: String,
    val all: List<String>
)

data class SiteStatus(
    val name: String,
    val url: String,
    val ok: Boolean? = null,
    val latencyMs: Int? = null
) {
    companion object {
        fun defaults(): List<SiteStatus> = listOf(
            SiteStatus("Google", "https://www.google.com/generate_204"),
            SiteStatus("GitHub", "https://github.com"),
            SiteStatus("YouTube", "https://www.youtube.com/generate_204"),
            SiteStatus("ChatGPT", "https://chatgpt.com"),
            SiteStatus("Cloudflare", "https://1.1.1.1/cdn-cgi/trace"),
            SiteStatus("Bilibili", "https://www.bilibili.com"),
            SiteStatus("Baidu", "https://www.baidu.com")
        )
    }
}

data class RuntimeSnapshot(
    val running: Boolean = false,
    val version: String = "",
    val groups: List<ProxyGroup> = emptyList(),
    val nodes: Map<String, ProxyNode> = emptyMap(),
    val activeConnections: Int = 0,
    val uploadTotal: Long = 0,
    val downloadTotal: Long = 0
)

data class AppSettings(
    val darkMode: Boolean = false,
    val dynamicColor: Boolean = true,
    val mixedPort: Int = 7890,
    val controllerPort: Int = 9097,
    val proxyMode: ProxyMode = ProxyMode.RULE,
    val userAgent: String = "",
    val verifyTls: Boolean = true,
    val activeProfileId: String? = null,
    val excludedPackages: Set<String> = emptySet(),
    val excludedDomains: List<String> = listOf("local"),
    val profiles: List<ProfileItem> = emptyList()
)

fun formatBytes(bytes: Long): String {
    val kb = 1024.0
    val mb = kb * 1024.0
    val gb = mb * 1024.0
    val b = bytes.toDouble()
    return when {
        b >= gb -> String.format("%.2f GB", b / gb)
        b >= mb -> String.format("%.2f MB", b / mb)
        b >= kb -> String.format("%.1f KB", b / kb)
        else -> "$bytes B"
    }
}
