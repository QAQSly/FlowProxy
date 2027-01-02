package com.qaqsly.flowproxy.core

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.time.LocalDate

internal data class Traffic(val up: Long = 0L, val down: Long = 0L) {
    operator fun plus(other: Traffic) = Traffic(up + other.up, down + other.down)

    fun since(previous: Traffic) = Traffic(
        if (up >= previous.up) up - previous.up else up,
        if (down >= previous.down) down - previous.down else down
    )
}

internal data class UsageHistory(val days: Map<LocalDate, Traffic> = emptyMap()) {
    fun record(today: LocalDate, delta: Traffic): UsageHistory {
        val recent = days.filterKeys { !it.isBefore(today.minusDays(29)) }.toMutableMap()
        if (delta != Traffic()) recent[today] = (recent[today] ?: Traffic()) + delta
        return UsageHistory(recent)
    }

    fun total(today: LocalDate, count: Long): Traffic =
        days.filterKeys { it in today.minusDays(count - 1)..today }.values.fold(Traffic(), Traffic::plus)

    fun save(file: File) {
        val rows = JSONArray()
        days.forEach { (day, traffic) ->
            rows.put(JSONObject().put("day", day.toString()).put("up", traffic.up).put("down", traffic.down))
        }
        atomicWrite(file, rows.toString())
    }

    companion object {
        fun load(file: File): UsageHistory {
            if (!file.exists()) return UsageHistory()
            val rows = JSONArray(file.readText())
            return UsageHistory((0 until rows.length()).associate { index ->
                val row = rows.getJSONObject(index)
                LocalDate.parse(row.getString("day")) to Traffic(row.getLong("up"), row.getLong("down"))
            })
        }
    }
}

// 每次 VPN 启动单独记录内核基线。绝不把连接详情、节点或域名写入统计文件。
internal class UsageSession(private val file: File, val port: Int) {
    private var last = Traffic()

    companion object {
        @Synchronized
        fun clear(file: File) {
            UsageHistory().save(file)
        }
    }

    fun sample(counters: Traffic, date: LocalDate = LocalDate.now()) = synchronized(Companion) {
        val history = UsageHistory.load(file)
        val next = history.record(date, counters.since(last))
        if (next != history) next.save(file)
        last = counters
    }
}
