package com.qaqsly.flowproxy.model

data class MobileScene(
    val name: String,
    val proxyMode: ProxyMode,
    val whitelist: Boolean,
    val excludedPackages: Set<String>,
    val domainRules: List<DomainRule>
) {
    companion object {
        const val PREVIOUS = "切换前的分流配置"

        fun capture(settings: AppSettings, name: String) = MobileScene(
            name.trim(), settings.proxyMode, settings.whitelist,
            settings.excludedPackages, settings.domainRules
        )
    }

    fun applyTo(current: AppSettings): AppSettings {
        val previous = capture(current, PREVIOUS)
        return current.copy(
            proxyMode = proxyMode,
            whitelist = whitelist,
            excludedPackages = excludedPackages,
            domainRules = domainRules,
            scenes = current.scenes.filterNot { it.name == PREVIOUS } + previous
        )
    }
}
