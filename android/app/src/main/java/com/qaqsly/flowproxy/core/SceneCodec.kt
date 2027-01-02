package com.qaqsly.flowproxy.core

import com.qaqsly.flowproxy.model.MobileScene
import com.qaqsly.flowproxy.model.ProxyMode
import org.json.JSONArray
import org.json.JSONObject

internal object SceneCodec {
    fun write(scenes: List<MobileScene>): JSONArray = JSONArray().apply {
        for (scene in scenes) put(JSONObject().apply {
            put("name", scene.name)
            put("proxy_mode", scene.proxyMode.mihomoValue)
            put("whitelist", scene.whitelist)
            put("excluded_packages", JSONArray(scene.excludedPackages.toList()))
            put("domain_rules", DomainCodec.write(scene.domainRules))
        })
    }

    fun read(root: JSONObject): List<MobileScene> {
        val entries = root.optJSONArray("mobile_scenes") ?: return emptyList()
        return List(entries.length()) { i ->
            val scene = entries.getJSONObject(i)
            val packages = scene.getJSONArray("excluded_packages")
            val name = scene.getString("name").trim()
            require(name.length in 1..32) { "场景名长度不正确" }
            MobileScene(
                name,
                ProxyMode.entries.first { it.mihomoValue == scene.getString("proxy_mode") },
                scene.getBoolean("whitelist"),
                List(packages.length()) { packages.getString(it) }.toSet(),
                DomainCodec.read(scene)
            )
        }
    }
}
