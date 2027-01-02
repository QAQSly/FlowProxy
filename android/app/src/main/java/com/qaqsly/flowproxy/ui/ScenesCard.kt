package com.qaqsly.flowproxy.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.qaqsly.flowproxy.model.AppSettings
import com.qaqsly.flowproxy.model.MobileScene

@Composable
internal fun ScenesCard(settings: AppSettings, onChange: (AppSettings, String, Boolean) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    var input by remember { mutableStateOf("") }
    var removing by remember { mutableStateOf<MobileScene?>(null) }
    val name = input.trim()
    val conflict = name == MobileScene.PREVIOUS || settings.scenes.any { it.name.equals(name, true) }
    Card(shape = RoundedCornerShape(20.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("分流场景", modifier = Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "收起" else "管理场景") }
            }
            if (expanded) {
                Text("保存当前出站模式、应用排除与域名规则。切换时保留订阅，并记录一次切换前的配置。",
                    style = MaterialTheme.typography.bodySmall)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = input, onValueChange = { if (it.length <= 32) input = it },
                        label = { Text(if (conflict) "场景名已使用" else "场景名") },
                        isError = conflict, singleLine = true, modifier = Modifier.weight(1f))
                    Button(enabled = name.isNotEmpty() && !conflict, onClick = {
                        val next = settings.copy(scenes = settings.scenes + MobileScene.capture(settings, name))
                        onChange(next, "已保存场景 $name", false)
                        input = ""
                    }) { Text("保存") }
                }
                settings.scenes.forEach { scene ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(scene.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text("${scene.proxyMode.label} · ${scene.excludedPackages.size} 个应用 · ${scene.domainRules.size} 条规则",
                                style = MaterialTheme.typography.bodySmall)
                        }
                        TextButton(onClick = {
                            val msg = if (scene.excludedPackages != settings.excludedPackages)
                                "场景已保存，应用排除更改需重启 VPN 生效" else "已切换至 ${scene.name}"
                            onChange(scene.applyTo(settings), msg, true)
                        }) { Text(if (scene.name == MobileScene.PREVIOUS) "恢复" else "切换") }
                        IconButton(onClick = { removing = scene }) {
                            Icon(Icons.Rounded.Delete, contentDescription = "删除场景")
                        }
                    }
                }
            }
        }
    }
    removing?.let { scene ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text("删除场景 ${scene.name}？") },
            text = { Text("当前使用的分流设置不会改变。") },
            confirmButton = {
                TextButton(onClick = {
                    onChange(settings.copy(scenes = settings.scenes - scene), "场景已删除", false)
                    removing = null
                }) { Text("删除") }
            },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("取消") } }
        )
    }
}
