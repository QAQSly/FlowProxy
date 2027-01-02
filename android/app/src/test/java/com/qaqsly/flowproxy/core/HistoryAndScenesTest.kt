package com.qaqsly.flowproxy.core

import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.DomainRule
import com.qaqsly.flowproxy.model.MobileScene
import com.qaqsly.flowproxy.model.ProxyMode
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.nio.file.Files
import java.time.LocalDate

class HistoryAndScenesTest {
    @Test fun deviceLocalSettingsAndUndoSurviveSceneSwitch() {
        val current = AppSettings(mixedPort = 4789, activeProfileId = "local", excludedPackages = setOf("a"))
        val work = MobileScene.capture(
            AppSettings(proxyMode = ProxyMode.GLOBAL, whitelist = true, excludedPackages = setOf("b")),
            "Work"
        )
        val switched = work.applyTo(current)
        assertEquals(4789, switched.mixedPort)
        assertEquals("local", switched.activeProfileId)
        assertEquals(setOf("b"), switched.excludedPackages)
        assertTrue(switched.whitelist)
        assertEquals(ProxyMode.GLOBAL, switched.proxyMode)
        val restored = switched.scenes.single().applyTo(switched)
        assertEquals(current.domainRules, restored.domainRules)
        assertEquals(current.excludedPackages, restored.excludedPackages)
        assertEquals(current.proxyMode, restored.proxyMode)
    }

    @Test fun backupIncludesScenesAndLegacyImportsKeepTargets() {
        val current = AppSettings(domainRules = listOf(DomainRule("example.com", target = "Group")))
        val saved = MobileScene.capture(current, "Office")
        val raw = SyncManager.exportJson(current.copy(scenes = listOf(saved)))
        assertEquals(listOf(saved), SyncManager.mergeRules(JSONObject(raw), AppSettings()).scenes)
        val legacy = JSONObject("""{"version":1,"excluded_domains":["example.com"]}""")
        assertEquals(current.domainRules, SyncManager.mergeRules(legacy, current).domainRules)
    }

    @Test fun cumulativeCountersSurviveRestartAndHandleReset() {
        val dir = Files.createTempDirectory("usage").toFile()
        val file = dir.resolve("usage.json")
        val day = LocalDate.of(2027, 1, 1)
        try {
            val first = UsageSession(file, 9097)
            first.sample(Traffic(10, 11), day)
            first.sample(Traffic(15, 20), day)
            first.sample(Traffic(2, 3), day)
            val restarted = UsageSession(file, 9097)
            restarted.sample(Traffic(3, 4), day.plusDays(1))
            val history = UsageHistory.load(file)
            assertEquals(Traffic(17, 23), history.days[day])
            assertEquals(Traffic(3, 4), history.total(day.plusDays(1), 1))
            assertEquals(Traffic(20, 27), history.total(day.plusDays(1), 7))
            UsageSession.clear(file)
            restarted.sample(Traffic(10, 10), day.plusDays(1))
            assertEquals(Traffic(7, 6), UsageHistory.load(file).total(day.plusDays(1), 7))
        } finally {
            file.delete()
            dir.delete()
        }
    }

    @Test fun rollingWindowsIncludeTodayAndTrimOldDays() {
        val today = LocalDate.of(2027, 1, 1)
        val history = (30L downTo 0L).fold(UsageHistory()) { history, ago ->
            history.record(today.minusDays(ago), Traffic(10, 20))
        }
        assertEquals(30, history.days.size)
        assertEquals(Traffic(10, 20), history.total(today, 1))
        assertEquals(Traffic(70, 140), history.total(today, 7))
        assertEquals(Traffic(300, 600), history.total(today, 30))
    }
}
