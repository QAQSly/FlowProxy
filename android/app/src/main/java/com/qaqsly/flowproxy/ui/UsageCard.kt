package com.qaqsly.flowproxy.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.qaqsly.flowproxy.core.UsageHistory
import com.qaqsly.flowproxy.core.UsageSession
import com.qaqsly.flowproxy.model.formatBytes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.time.LocalDate

@Composable
internal fun UsageCard(file: File, running: Boolean) {
    var history by remember { mutableStateOf<UsageHistory?>(null) }
    var days by remember { mutableIntStateOf(1) }
    var showDays by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var today by remember { mutableStateOf(LocalDate.now()) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(file, running, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            do {
                val loaded = withContext(Dispatchers.IO) { runCatching { UsageHistory.load(file) } }
                failed = loaded.isFailure
                history = loaded.getOrNull()
                today = LocalDate.now()
                if (running) delay(60_000L)
            } while (running)
        }
    }
    Card(shape = RoundedCornerShape(20.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("设备流量", modifier = Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                TextButton(onClick = { showDays = !showDays }) { Text(if (showDays) "收起" else "按日查看") }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(1, 7, 30).forEach { count ->
                    FilterChip(selected = days == count, onClick = { days = count },
                        label = { Text(if (count == 1) "今日" else "近 $count 天") })
                }
            }
            val data = history
            if (data != null) {
                val totals = data.total(today, days.toLong())
                Text("↓ ${formatBytes(totals.down)}    ↑ ${formatBytes(totals.up)}", style = MaterialTheme.typography.titleMedium)
                Text("仅统计本机内核流量，每分钟记录，保存近 30 天。", style = MaterialTheme.typography.bodySmall)
                if (showDays) {
                    val rows = data.days.filterKeys { it in today.minusDays(days - 1L)..today }.toSortedMap(reverseOrder())
                    if (rows.isEmpty()) Text("该时段尚无记录", style = MaterialTheme.typography.bodySmall)
                    rows.forEach { (date, traffic) ->
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text(date.toString(), style = MaterialTheme.typography.bodySmall)
                            Text("↓${formatBytes(traffic.down)}   ↑${formatBytes(traffic.up)}", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            } else Text(if (failed) "历史统计读取失败" else "正在读取…")
            if (showDays || failed) TextButton(onClick = { confirming = true }) { Text("清空统计") }
        }
    }
    if (confirming) {
        AlertDialog(
            onDismissRequest = { confirming = false },
            title = { Text("清空全部流量记录？") },
            text = { Text("将删除本机已记录的每日流量。VPN 运行期间仍会继续统计。") },
            dismissButton = { TextButton(onClick = { confirming = false }) { Text("取消") } },
            confirmButton = {
                TextButton(onClick = {
                    confirming = false
                    scope.launch {
                        val result = withContext(Dispatchers.IO) { runCatching { UsageSession.clear(file) } }
                        failed = result.isFailure
                        history = if (result.isSuccess) UsageHistory() else null
                    }
                }) { Text("清空") }
            }
        )
    }
}
