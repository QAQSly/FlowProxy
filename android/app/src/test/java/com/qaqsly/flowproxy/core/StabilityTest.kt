package com.qaqsly.flowproxy.core

import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.DomainRule
import org.json.JSONObject
import org.json.JSONArray
import org.junit.Assert.*
import org.junit.Test
import java.io.File

class StabilityTest {
    @Test fun copiedDiagnosticsBoundLineCountAndHideLinks() {
        val log = File.createTempFile("diagnostic", ".log")
        try {
            log.writeText("x".repeat(70_000) + "\n" + "line\n".repeat(100) +
                "failed https://example.org/sub?token=private\n")
            val tail = diagnosticTail(log)
            assertEquals(60, tail.size)
            assertEquals("failed [链接已隐藏]", tail.last())
        } finally {
            log.delete()
        }
    }

    @Test fun routeTraceAndDiagnosticLabels() {
        val sample = JSONArray("""[{"metadata":{"host":"example.test"},"rule":"Domain","rulePayload":"example.test","chains":["node","group"]}]""")
        val trace = readTraces(sample).single()
        assertEquals("group → node", trace.outbound)
        assertEquals("Domain · example.test", trace.rule)
        assertNull(httpResult(204))
        assertEquals("受限", httpResult(403))
        assertEquals("限流", httpResult(429))
    }

    @Test fun stableRoutesOutrankFlakyRoutes() {
        assertTrue(rankDelay(listOf(70, 68), 72) < rankDelay(listOf(20, 0), 18))
        assertTrue(rankDelay(listOf(10), 0).isInfinite())
    }

    private val subscription = """
        mixed-port: 1234
        proxy-groups: [{name: Fast, type: select, proxies: [DIRECT]}]
        rules: ['MATCH,Fast']
    """.trimIndent()

    @Test fun v2RoundTripAndOldClientsOnlySeeDirectSuffixes() {
        val settings = AppSettings(
            excludedPackages = setOf("com.example.backup"),
            domainRules = listOf(
                DomainRule("example.org", kind = "domain", target = "Fast", note = "work"),
                DomainRule("internal", kind = "domain_keyword", enabled = false),
                DomainRule("direct.test")
            )
        )
        val backup = JSONObject(SyncManager.exportJson(settings))
        assertEquals(2, backup.getInt("version"))
        assertEquals(1, backup.getJSONArray("excluded_domains").length())
        val restored = SyncManager.mergeRules(backup, AppSettings(
            excludedPackages = setOf("com.example.local"),
            domainRules = emptyList()
        ))
        assertEquals(settings.domainRules, restored.domainRules)
        assertEquals(setOf("com.example.local", "com.example.backup"), restored.excludedPackages)
        val rendered = RuntimeConfig.render(subscription, restored)
        assertTrue(rendered.yaml.contains("DOMAIN,example.org,Fast"))
        assertFalse(rendered.yaml.contains("DOMAIN-KEYWORD"))
        assertTrue(rendered.yaml.contains("mixed-port: 7890"))
        assertTrue(rendered.yaml.indexOf("DOMAIN,example.org,Fast") < rendered.yaml.indexOf("MATCH,Fast"))
    }

    @Test fun legacyDomainsAndUnknownTargetsDoNotLeak() {
        val restored = SyncManager.mergeRules(
            JSONObject("""{"version":1,"excluded_domains":["EXAMPLE.org"],"verify_tls":false}"""),
            AppSettings(domainRules = emptyList())
        )
        assertTrue(restored.verifyTls)
        assertEquals("example.org", restored.domainRules.single().pattern)
        assertEquals("DIRECT", restored.domainRules.single().target)
        val updated = SyncManager.mergeRules(
            JSONObject("""{"version":2,"domain_rules":[{"pattern":"example.org","kind":"domain_suffix","target":"missing"}]}"""),
            restored
        )
        val rendered = RuntimeConfig.render(subscription, updated)
        assertEquals(listOf("example.org"), rendered.unavailable)
        assertTrue(rendered.yaml.contains("DOMAIN-SUFFIX,example.org,REJECT"))
        assertFalse(rendered.yaml.contains("DOMAIN-SUFFIX,example.org,DIRECT"))
    }

    @Test fun whitelistAndMalformedProfiles() {
        val settings = AppSettings(whitelist = true, domainRules = listOf(DomainRule("example.com", target = "")))
        val rendered = RuntimeConfig.render(subscription, settings)
        assertTrue(rendered.yaml.contains("DOMAIN-SUFFIX,example.com,Fast"))
        assertTrue(rendered.yaml.contains("MATCH,DIRECT"))
        assertFalse(rendered.yaml.contains("MATCH,Fast"))
        listOf("<html>expired</html>", "error: 401", "proxies: [", "rules: broken").forEach {
            assertTrue(runCatching { RuntimeConfig.render(it, settings) }.isFailure)
        }
        assertTrue(runCatching { DomainRule("example.com,DIRECT") }.isFailure)
    }

    @Test fun updateIntegrityRejectsModifiedBodyAndInvalidMetadata() {
        val file = File.createTempFile("sample", ".apk")
        try {
            val digest = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            atomicWrite(file, "abc")
            ReleaseIntegrity.checkDigest(file, digest)
            atomicWrite(file, "changed")
            assertTrue(runCatching { ReleaseIntegrity.checkDigest(file, digest) }.isFailure)
            assertFalse(ReleaseIntegrity.validDigest("sha256:abcd"))
        } finally {
            file.delete()
        }
    }
}
