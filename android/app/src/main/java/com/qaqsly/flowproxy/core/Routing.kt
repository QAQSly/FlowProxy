package com.qaqsly.flowproxy.core

import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.DomainRule
import org.json.JSONArray
import org.json.JSONObject
import org.snakeyaml.engine.v2.api.Dump
import org.snakeyaml.engine.v2.api.DumpSettings
import org.snakeyaml.engine.v2.api.Load
import org.snakeyaml.engine.v2.api.LoadSettings
import org.snakeyaml.engine.v2.common.FlowStyle
import java.util.UUID

internal object DomainCodec {
    fun read(source: JSONObject, legacy: String = "excluded_domains"): List<DomainRule> {
        val rules = source.optJSONArray("domain_rules")
        if (rules == null) {
            val domains = source.optJSONArray(legacy) ?: return emptyList()
            return List(domains.length()) { DomainRule(domains.getString(it).trim().lowercase()) }
        }
        return List(rules.length()) { i ->
            val rule = rules.getJSONObject(i)
            DomainRule(
                pattern = rule.getString("pattern").trim(),
                id = rule.optString("id").ifBlank { UUID.randomUUID().toString() },
                kind = rule.getString("kind"),
                target = rule.optString("target").trim(),
                enabled = rule.optBoolean("enabled", true),
                note = rule.optString("note")
            )
        }
    }

    fun write(rules: List<DomainRule>) = JSONArray().apply {
        for (rule in rules) {
            put(JSONObject().apply {
                put("id", rule.id)
                put("pattern", rule.pattern)
                put("kind", rule.kind)
                put("target", rule.target)
                put("enabled", rule.enabled)
                put("note", rule.note)
            })
        }
    }
}

internal data class RenderedConfig(val yaml: String, val unavailable: List<String>)

internal object RuntimeConfig {
    private val load = LoadSettings.builder()
        .setAllowDuplicateKeys(false)
        .setCodePointLimit(8 * 1024 * 1024)
        .setMaxAliasesForCollections(256)
        .build()
    private val dump = DumpSettings.builder()
        .setDefaultFlowStyle(FlowStyle.BLOCK)
        .setSplitLines(false)
        .build()

    fun render(raw: String, settings: AppSettings): RenderedConfig {
        val source = try {
            Load(load).loadFromString(raw.removePrefix("\uFEFF")) as? Map<*, *>
        } catch (_: Exception) {
            null
        } ?: error("订阅不是有效的 Clash YAML")
        require(source["proxies"] is List<*> || source["proxy-providers"] is Map<*, *> ||
            source["proxy-groups"] is List<*> || source["rules"] is List<*>) {
            "订阅缺少节点、策略组或规则"
        }
        fun names(key: String) = (source[key] as? List<*>)?.mapNotNull {
            (it as? Map<*, *>)?.get("name")?.toString()
        }.orEmpty()
        val groups = names("proxy-groups")
        val known = (groups + names("proxies") + listOf("DIRECT", "REJECT", "REJECT-DROP", "PASS")).toSet()
        val unavailable = mutableListOf<String>()
        val primary = groups.firstOrNull { it !in listOf("DIRECT", "REJECT") }
        val rules = settings.domainRules.filter { it.enabled }.map { rule ->
            val target = rule.target.ifBlank { if (settings.whitelist) primary.orEmpty() else "DIRECT" }
            // 未知目标不能静默降级为直连，保留原目标供切换订阅时恢复。
            val resolved = if (target.isNotBlank() && target in known) target else {
                unavailable.add(rule.pattern)
                "REJECT"
            }
            "${rule.label},${rule.pattern},$resolved"
        }
        val config = LinkedHashMap<Any?, Any?>(source)
        for (key in listOf("port", "socks-port", "redir-port", "tproxy-port", "bind-address")) {
            config.remove(key)
        }
        config["mixed-port"] = settings.mixedPort
        config["allow-lan"] = false
        config["mode"] = settings.proxyMode.mihomoValue
        config["log-level"] = "info"
        config["external-controller"] = "127.0.0.1:${settings.controllerPort}"
        config["secret"] = ""
        val original = source["rules"] ?: emptyList<String>()
        require(original is List<*> && original.all { it is String }) { "订阅 rules 格式有误" }
        config["rules"] = if (settings.whitelist) rules + "MATCH,DIRECT" else rules + original
        return RenderedConfig(Dump(dump).dumpToString(config), unavailable)
    }
}
