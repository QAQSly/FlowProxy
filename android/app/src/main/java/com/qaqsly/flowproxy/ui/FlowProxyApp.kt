package com.qaqsly.flowproxy.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.ApplicationInfo
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import com.qaqsly.flowproxy.core.SyncManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.qaqsly.flowproxy.core.AndroidUpdateInfo
import com.qaqsly.flowproxy.core.AppUpdater
import com.qaqsly.flowproxy.core.ConfigStore
import com.qaqsly.flowproxy.core.checkNetwork
import com.qaqsly.flowproxy.core.RouteTrace
import com.qaqsly.flowproxy.core.rankDelay
import com.qaqsly.flowproxy.core.FlowVpnService
import com.qaqsly.flowproxy.core.MihomoCore
import com.qaqsly.flowproxy.model.*
import com.qaqsly.flowproxy.ui.theme.FlowProxyTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private enum class Tab(val label: String, val icon: ImageVector) {
    DASHBOARD("仪表盘", Icons.Rounded.Dashboard),
    PROXIES("节点", Icons.Rounded.Public),
    RULES("分流", Icons.Rounded.Shield),
    PROFILES("订阅", Icons.Rounded.Layers),
    SETTINGS("设置", Icons.Rounded.Settings)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FlowProxyApp(
    onRequestStartVpn: () -> Unit,
    onRequestStopVpn: () -> Unit
) {
    val context = LocalContext.current
    val store = remember { ConfigStore(context) }
    var settings by remember { mutableStateOf(store.loadSettings()) }
    var snapshot by remember { mutableStateOf(RuntimeSnapshot()) }
    var currentTab by remember { mutableStateOf(Tab.DASHBOARD) }
    var selectedGroup by remember { mutableStateOf<String?>(null) }
    var sites by remember { mutableStateOf(SiteStatus.defaults()) }
    var checks by remember { mutableStateOf<List<String>>(emptyList()) }
    var checking by remember { mutableStateOf(false) }
    var installedApps by remember { mutableStateOf<List<InstalledAppInfo>>(emptyList()) }
    var appsLoaded by remember { mutableStateOf(false) }
    var updateInfo by remember { mutableStateOf<AndroidUpdateInfo?>(null) }
    var updating by remember { mutableStateOf(false) }
    var snackbarMsg by remember { mutableStateOf<String?>(null) }
    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    fun syncFromRawJson(rawJson: String) {
        scope.launch(Dispatchers.IO) {
            try {
                val res = SyncManager.applyPayload(rawJson, settings, store)
                withContext(Dispatchers.Main) {
                    settings = res.updatedSettings
                    store.saveSettings(res.updatedSettings)
                    snackbarMsg = res.message
                }
            } catch (e: Exception) {
                withContext(Dispatchers.Main) {
                    snackbarMsg = "同步失败：${e.message}"
                }
            }
        }
    }

    fun syncFromLanUrl(url: String) {
        snackbarMsg = "正在从电脑拉取配置..."
        scope.launch(Dispatchers.IO) {
            try {
                val raw = SyncManager.fetchFromLanUrl(url)
                val res = SyncManager.applyPayload(raw, settings, store)
                withContext(Dispatchers.Main) {
                    settings = res.updatedSettings
                    store.saveSettings(res.updatedSettings)
                    snackbarMsg = res.message
                }
            } catch (e: Exception) {
                withContext(Dispatchers.Main) {
                    snackbarMsg = "局域网同步失败：${e.message}"
                }
            }
        }
    }

    val qrScannerLauncher = rememberLauncherForActivityResult(ScanContract()) { result ->
        val content = result.contents
        if (!content.isNullOrBlank()) {
            syncFromLanUrl(content)
        }
    }

    val exportBackupLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/json")
    ) { uri ->
        if (uri != null) {
            scope.launch(Dispatchers.IO) {
                try {
                    val json = SyncManager.exportJson(settings)
                    context.contentResolver.openOutputStream(uri)?.use { it.write(json.toByteArray()) }
                    withContext(Dispatchers.Main) { snackbarMsg = "配置备份导出成功" }
                } catch (e: Exception) {
                    withContext(Dispatchers.Main) { snackbarMsg = "导出失败：${e.message}" }
                }
            }
        }
    }

    val importBackupLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument()
    ) { uri ->
        if (uri != null) {
            scope.launch(Dispatchers.IO) {
                try {
                    val raw = context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }
                        ?: throw IllegalStateException("无法读取文件")
                    syncFromRawJson(raw)
                } catch (e: Exception) {
                    withContext(Dispatchers.Main) { snackbarMsg = "导入失败：${e.message}" }
                }
            }
        }
    }

    fun updateSettings(next: AppSettings, reloadCore: Boolean = false) {
        settings = next
        store.saveSettings(next)
        if (reloadCore && snapshot.running) {
            scope.launch(Dispatchers.IO) {
                try {
                    MihomoCore.reloadConfig(store, next)
                    val snap = MihomoCore.fetchSnapshot(next.controllerPort)
                    withContext(Dispatchers.Main) { snapshot = snap }
                } catch (_: Exception) {
                    withContext(Dispatchers.Main) { snackbarMsg = "配置未生效，请检查订阅与分流规则" }
                }
            }
        }
    }

    LaunchedEffect(snackbarMsg) {
        snackbarMsg?.let {
            snackbarHostState.showSnackbar(it)
            snackbarMsg = null
        }
    }

    // 轻量后台轮询核心运行状态
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(settings.controllerPort, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                val snap = withContext(Dispatchers.IO) {
                    MihomoCore.fetchSnapshot(settings.controllerPort)
                }
                snapshot = snap
                if (selectedGroup == null || snap.groups.none { it.name == selectedGroup }) {
                    selectedGroup = snap.groups.firstOrNull()?.name
                }
                delay(2000)
            }
        }
    }

    // 切换页面时按需立刻刷新节点或加载应用列表
    LaunchedEffect(currentTab) {
        if (currentTab == Tab.PROXIES) {
            val snap = withContext(Dispatchers.IO) { MihomoCore.fetchSnapshot(settings.controllerPort) }
            snapshot = snap
            if (selectedGroup == null || snap.groups.none { it.name == selectedGroup }) {
                selectedGroup = snap.groups.firstOrNull()?.name
            }
        } else if (currentTab == Tab.RULES && !appsLoaded) {
            installedApps = withContext(Dispatchers.IO) { loadInstalledApps(context) }
            appsLoaded = true
        }
    }

    // 启动 4 秒后静默检查一次 GitHub 新版本 + 后台按每条订阅的间隔自动更新订阅
    LaunchedEffect(Unit) {
        delay(4000)
        runCatching {
            withContext(Dispatchers.IO) { AppUpdater.checkLatest(settings.mixedPort, snapshot.running) }
        }.onSuccess { info ->
            if (info != null) updateInfo = info
        }
        while (true) {
            val nowSec = System.currentTimeMillis() / 1000L
            val due = settings.profiles.filter {
                it.autoUpdateHours > 0 && (nowSec - it.updatedTimestamp) >= it.autoUpdateHours * 3600L
            }
            for (prof in due) {
                runCatching {
                    withContext(Dispatchers.IO) { store.refreshSubscription(prof, settings) }
                }.onSuccess { updated ->
                    val nextList = settings.profiles.map { if (it.id == updated.id) updated else it }
                    updateSettings(settings.copy(profiles = nextList), reloadCore = updated.id == settings.activeProfileId)
                }
            }
            delay(600_000L)
        }
    }

    FlowProxyTheme(darkTheme = settings.darkMode, dynamicColor = settings.dynamicColor) {
        Scaffold(
            snackbarHost = { SnackbarHost(snackbarHostState) },
            topBar = {
                TopAppBar(
                    title = {
                        Text(
                            text = currentTab.label,
                            fontWeight = FontWeight.SemiBold
                        )
                    },
                    actions = {
                        IconButton(onClick = {
                            updateSettings(settings.copy(darkMode = !settings.darkMode))
                        }) {
                            Icon(
                                if (settings.darkMode) Icons.Rounded.LightMode else Icons.Rounded.DarkMode,
                                contentDescription = "切换主题"
                            )
                        }
                    }
                )
            },
            bottomBar = {
                NavigationBar {
                    Tab.entries.forEach { tab ->
                        NavigationBarItem(
                            selected = currentTab == tab,
                            onClick = { currentTab = tab },
                            icon = { Icon(tab.icon, contentDescription = tab.label) },
                            label = { Text(tab.label, maxLines = 1) }
                        )
                    }
                }
            }
        ) { innerPadding ->
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
            ) {
                when (currentTab) {
                    Tab.DASHBOARD -> DashboardScreen(
                        settings = settings,
                        snapshot = snapshot,
                        vpnRunning = FlowVpnService.isRunning || snapshot.running,
                        sites = sites,
                        onToggleVpn = {
                            if (FlowVpnService.isRunning || snapshot.running) {
                                onRequestStopVpn()
                                snackbarMsg = "代理服务已停止"
                            } else {
                                onRequestStartVpn()
                                snackbarMsg = "正在启动代理服务..."
                            }
                        },
                        onSelectMode = { mode ->
                            updateSettings(settings.copy(proxyMode = mode))
                            if (snapshot.running) {
                                scope.launch(Dispatchers.IO) {
                                    runCatching { MihomoCore.setMode(settings.controllerPort, mode) }
                                }
                            }
                        },
                        usageFile = store.usageFile,
                        onSceneChange = { next, message, reload ->
                            updateSettings(next, reloadCore = reload)
                            snackbarMsg = message
                        },
                        checks = checks,
                        checking = checking,
                        onCheckSites = {
                            checking = true
                            val current = settings
                            val viaProxy = snapshot.running || FlowVpnService.isRunning
                            scope.launch {
                                try {
                                    val diagnostics = async(Dispatchers.IO) { checkNetwork(context, store, current) }
                                    val results = SiteStatus.defaults().map { s ->
                                        async(Dispatchers.IO) { MihomoCore.checkSite(current.mixedPort, viaProxy, s) }
                                    }.awaitAll()
                                    checks = diagnostics.await() + if (viaProxy) "检测路径 · 本机代理" else "检测路径 · 直连"
                                    sites = results
                                    snackbarMsg = "网站检测完成：${results.count { it.ok == true }}/${results.size} 可访问"
                                } finally {
                                    checking = false
                                }
                            }
                        },
                        onCopyDiagnosticLog = {
                            val text = MihomoCore.readDiagnosticLog(context, store)
                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            cm.setPrimaryClip(ClipData.newPlainText("FlowProxyLog", text))
                            snackbarMsg = "已复制诊断摘要，请在分享前核对域名与 IP"
                        }
                    )

                    Tab.PROXIES -> ProxiesScreen(
                        snapshot = snapshot,
                        selectedGroup = selectedGroup,
                        onSelectGroup = { selectedGroup = it },
                        onSelectNode = { group, node ->
                            scope.launch(Dispatchers.IO) {
                                val switched = runCatching { MihomoCore.selectProxy(settings.controllerPort, group, node) }.isSuccess
                                val snap = MihomoCore.fetchSnapshot(settings.controllerPort)
                                withContext(Dispatchers.Main) {
                                    snapshot = snap
                                    snackbarMsg = if (switched) "已切换至 $node" else "当前策略组不支持手动切换或内核未响应"
                                }
                            }
                        },
                        onTestAll = { group ->
                            scope.launch(Dispatchers.IO) {
                                group.all.chunked(6).forEach { chunk ->
                                    chunk.map { n ->
                                        async { MihomoCore.testNodeDelay(settings.controllerPort, n) }
                                    }.awaitAll()
                                }
                                val snap = MihomoCore.fetchSnapshot(settings.controllerPort)
                                withContext(Dispatchers.Main) {
                                    snapshot = snap
                                    snackbarMsg = "延迟测速完成"
                                }
                            }
                        },
                        onPickFastest = { group, candidates ->
                            snackbarMsg = "正在从 ${candidates.size} 个节点中择优…"
                            scope.launch(Dispatchers.IO) {
                                val groupNames = snapshot.groups.map { it.name }.toSet()
                                val valid = candidates.filter {
                                    !it.equals("DIRECT", true) && !it.equals("REJECT", true) && it !in groupNames
                                }
                                val history = snapshot.nodes
                                val measured = mutableMapOf<String, Int>()
                                valid.chunked(6).forEach { chunk ->
                                    val results = chunk.map { n ->
                                        async { n to MihomoCore.testNodeDelay(settings.controllerPort, n) }
                                    }.awaitAll()
                                    for ((n, ms) in results) {
                                        if (ms != null && ms > 0) measured[n] = ms
                                    }
                                }
                                val scores = measured.mapValues { (n, ms) -> rankDelay(history[n]?.delayHistory.orEmpty(), ms) }
                                val best = scores.minByOrNull { it.value }
                                if (best != null) {
                                    // 当前节点差距小于 10% 时保持连接，减少频繁切换。
                                    val keep = (scores[group.now] ?: Double.POSITIVE_INFINITY) <= best.value * 1.10
                                    val chosen = if (keep) group.now else best.key
                                    val switched = keep || runCatching {
                                        MihomoCore.selectProxy(settings.controllerPort, group.name, chosen)
                                    }.isSuccess
                                    val snap = MihomoCore.fetchSnapshot(settings.controllerPort)
                                    withContext(Dispatchers.Main) {
                                        snapshot = snap
                                        snackbarMsg = when {
                                            !switched -> "切换失败，请检查策略组是否支持手动选择"
                                            keep -> "当前节点表现稳定，继续使用 $chosen"
                                            else -> "已择优切至 $chosen (${measured[chosen]} ms)"
                                        }
                                    }
                                } else {
                                    withContext(Dispatchers.Main) {
                                        snackbarMsg = "候选节点均测速超时"
                                    }
                                }
                            }
                        }
                    )

                    Tab.RULES -> RulesScreen(
                        settings = settings,
                        apps = installedApps,
                        appsLoaded = appsLoaded,
                        snapshot = snapshot,
                        onToggleApp = { pkg ->
                            val next = settings.excludedPackages.toMutableSet()
                            if (next.contains(pkg)) next.remove(pkg) else next.add(pkg)
                            updateSettings(settings.copy(excludedPackages = next))
                            snackbarMsg = if (FlowVpnService.isRunning) {
                                "已更新应用排除（重启 VPN 后立即生效）"
                            } else {
                                "已更新应用排除列表"
                            }
                        },
                        onToggleRule = { rule ->
                            updateSettings(settings.copy(domainRules = settings.domainRules.map {
                                if (it == rule) it.copy(enabled = !it.enabled) else it
                            }), reloadCore = true)
                        },
                        onWhitelist = { whitelist ->
                            updateSettings(settings.copy(whitelist = whitelist), reloadCore = true)
                        },
                        onAddDomain = { dom, kind, target ->
                            val clean = dom.trim().lowercase()
                            if (clean.isEmpty() || clean.any { it == ',' || it.isWhitespace() || it.isISOControl() }) {
                                snackbarMsg = "请输入有效域名"
                            } else if (target.any { it == ',' || it.isISOControl() }) {
                                snackbarMsg = "出口名称无效"
                            } else {
                                val old = settings.domainRules.find { it.kind == kind && it.pattern.equals(clean, true) }
                                val rule = old?.copy(target = target, enabled = true)
                                    ?: DomainRule(clean, kind = kind, target = target)
                                updateSettings(settings.copy(domainRules = listOf(rule) + settings.domainRules.filterNot { it == old }),
                                    reloadCore = true)
                                snackbarMsg = "已保存分流规则：$clean"
                            }
                        },
                        onRemoveDomain = { dom ->
                            updateSettings(
                                settings.copy(domainRules = settings.domainRules - dom),
                                reloadCore = true
                            )
                        }
                    )

                    Tab.PROFILES -> ProfilesScreen(
                        settings = settings,
                        onImport = { name, url ->
                            scope.launch(Dispatchers.IO) {
                                try {
                                    val item = store.downloadSubscription(name, url, settings)
                                    val next = settings.copy(
                                        profiles = listOf(item) + settings.profiles,
                                        activeProfileId = item.id
                                    )
                                    withContext(Dispatchers.Main) {
                                        updateSettings(next, reloadCore = true)
                                        snackbarMsg = "订阅导入成功"
                                    }
                                } catch (e: Exception) {
                                    withContext(Dispatchers.Main) {
                                        snackbarMsg = "导入失败：${e.message}"
                                    }
                                }
                            }
                        },
                        onSelect = { id ->
                            updateSettings(settings.copy(activeProfileId = id), reloadCore = true)
                            snackbarMsg = "已切换订阅"
                        },
                        onRefresh = { prof ->
                            scope.launch(Dispatchers.IO) {
                                try {
                                    val updated = store.refreshSubscription(prof, settings)
                                    val nextList = settings.profiles.map { if (it.id == updated.id) updated else it }
                                    withContext(Dispatchers.Main) {
                                        updateSettings(settings.copy(profiles = nextList), reloadCore = true)
                                        snackbarMsg = "订阅更新成功"
                                    }
                                } catch (e: Exception) {
                                    withContext(Dispatchers.Main) {
                                        snackbarMsg = "更新失败：${e.message}"
                                    }
                                }
                            }
                        },
                        onRestore = { profile ->
                            scope.launch {
                                try {
                                    val restored = withContext(Dispatchers.IO) { store.restorePrevious(profile, settings) }
                                    val profiles = settings.profiles.map { if (it.id == restored.id) restored else it }
                                    updateSettings(settings.copy(profiles = profiles), reloadCore = settings.activeProfileId == restored.id)
                                    snackbarMsg = "已恢复上一版订阅并暂停自动更新"
                                } catch (e: Exception) {
                                    snackbarMsg = "恢复失败：${e.message}"
                                }
                            }
                        },
                        onDelete = { id ->
                            val remain = settings.profiles.filterNot { it.id == id }
                            val active = if (settings.activeProfileId == id) remain.firstOrNull()?.id else settings.activeProfileId
                            updateSettings(settings.copy(profiles = remain, activeProfileId = active))
                        },
                        onSetAutoUpdate = { id, hours ->
                            val nextList = settings.profiles.map {
                                if (it.id == id) it.copy(autoUpdateHours = hours) else it
                            }
                            updateSettings(settings.copy(profiles = nextList))
                            snackbarMsg = if (hours == 0) "已关闭该订阅自动更新" else "已设置每 ${hours} 小时自动更新"
                        }
                    )

                    Tab.SETTINGS -> SettingsScreen(
                        settings = settings,
                        updateInfo = updateInfo,
                        updating = updating,
                        onUpdate = { updateSettings(it) },
                        onScanQrSync = {
                            val opts = ScanOptions().apply {
                                setPrompt("扫描电脑端 FlowProxy 同步二维码")
                                setBeepEnabled(false)
                                setOrientationLocked(false)
                            }
                            qrScannerLauncher.launch(opts)
                        },
                        onLanUrlSync = { syncFromLanUrl(it) },
                        onExportBackup = { exportBackupLauncher.launch("flowproxy-backup.json") },
                        onImportBackup = { importBackupLauncher.launch(arrayOf("application/json", "*/*")) },
                        onCopyLog = {
                            val text = MihomoCore.readDiagnosticLog(context, store)
                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            cm.setPrimaryClip(ClipData.newPlainText("FlowProxyLog", text))
                            snackbarMsg = "已复制诊断摘要，请在分享前核对域名与 IP"
                        },
                        onCheckUpdate = {
                            scope.launch(Dispatchers.IO) {
                                try {
                                    val info = AppUpdater.checkLatest(settings.mixedPort, snapshot.running)
                                    withContext(Dispatchers.Main) {
                                        updateInfo = info
                                        snackbarMsg = if (info != null) {
                                            "发现新版本 ${info.latestVersion}"
                                        } else {
                                            "当前 v${AppUpdater.CURRENT_VERSION} 已是最新版本"
                                        }
                                    }
                                } catch (e: Exception) {
                                    withContext(Dispatchers.Main) {
                                        snackbarMsg = "检查更新失败：${e.message}"
                                    }
                                }
                            }
                        },
                        onDownloadUpdate = { info ->
                            updating = true
                            snackbarMsg = "正在下载新版 APK..."
                            scope.launch(Dispatchers.IO) {
                                try {
                                    AppUpdater.downloadAndInstallApk(context, info, settings.mixedPort, snapshot.running)
                                } catch (e: Exception) {
                                    withContext(Dispatchers.Main) {
                                        snackbarMsg = "下载更新失败：${e.message}"
                                    }
                                } finally {
                                    withContext(Dispatchers.Main) { updating = false }
                                }
                            }
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun DashboardScreen(
    settings: AppSettings,
    snapshot: RuntimeSnapshot,
    vpnRunning: Boolean,
    sites: List<SiteStatus>,
    usageFile: java.io.File,
    onSceneChange: (AppSettings, String, Boolean) -> Unit,
    checks: List<String>,
    checking: Boolean,
    onToggleVpn: () -> Unit,
    onSelectMode: (ProxyMode) -> Unit,
    onCheckSites: () -> Unit,
    onCopyDiagnosticLog: () -> Unit
) {
    val scope = rememberCoroutineScope()
    var traces by remember(snapshot.running) { mutableStateOf<List<RouteTrace>?>(null) }
    var traceError by remember(snapshot.running) { mutableStateOf(false) }
    val activeName = settings.profiles.firstOrNull { it.id == settings.activeProfileId }?.name
        ?: "未导入订阅（请先前往「订阅」页）"

    LazyColumn(
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        item {
            Card(
                shape = RoundedCornerShape(24.dp),
                colors = CardDefaults.cardColors(
                    containerColor = if (vpnRunning) MaterialTheme.colorScheme.primaryContainer
                    else MaterialTheme.colorScheme.surfaceContainerLow
                )
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(20.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = if (vpnRunning) "代理服务运行中" else "代理服务未启动",
                            style = MaterialTheme.typography.titleLarge,
                            fontWeight = FontWeight.SemiBold
                        )
                        Spacer(Modifier.height(4.dp))
                        Text(
                            text = "当前订阅：$activeName",
                            style = MaterialTheme.typography.bodySmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        if (snapshot.running) {
                            Text(
                                text = "内核 ${snapshot.version} · 活跃连接 ${snapshot.activeConnections} · ↓${formatBytes(snapshot.downloadTotal)} ↑${formatBytes(snapshot.uploadTotal)}",
                                style = MaterialTheme.typography.labelSmall
                            )
                        } else if (!FlowVpnService.lastError.isNullOrBlank()) {
                            Text(
                                text = "状态提示：${FlowVpnService.lastError}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.error
                            )
                            Spacer(Modifier.height(6.dp))
                            OutlinedButton(onClick = onCopyDiagnosticLog) {
                                Text("复制诊断摘要")
                            }
                        }
                    }
                    Spacer(Modifier.width(12.dp))
                    FilledTonalButton(onClick = onToggleVpn) {
                        Icon(Icons.Rounded.PowerSettingsNew, contentDescription = null)
                        Spacer(Modifier.width(6.dp))
                        Text(if (vpnRunning) "停止" else "启动")
                    }
                }
            }
        }

        item { ScenesCard(settings, onSceneChange) }
        item { UsageCard(usageFile, vpnRunning) }

        if (snapshot.running) {
            item {
                Card(shape = RoundedCornerShape(20.dp)) {
                    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("分流追踪", modifier = Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                            TextButton(onClick = {
                                scope.launch {
                                    traces = runCatching {
                                        withContext(Dispatchers.IO) { MihomoCore.traces(settings.controllerPort) }
                                    }.getOrNull()
                                    traceError = traces == null
                                }
                            }) { Text(if (traces == null) "查看当前连接" else "刷新") }
                            if (traces != null) TextButton(onClick = { traces = null }) { Text("收起") }
                        }
                        when {
                            traceError -> Text("读取失败，请检查内核状态")
                            traces == null -> Text("仅按需显示最多 20 条连接，不记录域名历史。", style = MaterialTheme.typography.bodySmall)
                            traces.isNullOrEmpty() -> Text("暂无活跃连接")
                            else -> traces.orEmpty().forEach { trace ->
                                Text(trace.host, fontWeight = FontWeight.Medium)
                                Text(trace.rule + " → " + trace.outbound, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        }

        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("出站模式", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        ProxyMode.entries.forEach { mode ->
                            FilterChip(
                                selected = settings.proxyMode == mode,
                                onClick = { onSelectMode(mode) },
                                label = { Text(mode.label) },
                                modifier = Modifier.weight(1f)
                            )
                        }
                    }
                }
            }
        }

        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text("网络诊断", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        FilledTonalButton(onClick = onCheckSites, enabled = !checking) {
                            Text(if (checking) "检测中" else "一键检测")
                        }
                    }
                    checks.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
                    sites.chunked(2).forEach { rowSites ->
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                            rowSites.forEach { s ->
                                Surface(
                                    shape = RoundedCornerShape(12.dp),
                                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                                    modifier = Modifier.weight(1f)
                                ) {
                                    Row(
                                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically
                                    ) {
                                        Text(s.name, style = MaterialTheme.typography.bodyMedium)
                                        val txt = when (s.ok) {
                                            true -> "${s.latencyMs ?: 0}ms"
                                            false -> s.detail ?: "不可达"
                                            null -> "未测"
                                        }
                                        val col = when (s.ok) {
                                            true -> Color(0xFF146C2E)
                                            false -> MaterialTheme.colorScheme.error
                                            null -> MaterialTheme.colorScheme.onSurfaceVariant
                                        }
                                        Text(txt, style = MaterialTheme.typography.labelSmall, color = col)
                                    }
                                }
                            }
                            if (rowSites.size == 1) Spacer(Modifier.weight(1f))
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ProxiesScreen(
    snapshot: RuntimeSnapshot,
    selectedGroup: String?,
    onSelectGroup: (String) -> Unit,
    onSelectNode: (String, String) -> Unit,
    onTestAll: (ProxyGroup) -> Unit,
    onPickFastest: (ProxyGroup, List<String>) -> Unit
) {
    var search by remember { mutableStateOf("") }
    val group = snapshot.groups.firstOrNull { it.name == selectedGroup }

    Column(modifier = Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (!snapshot.running) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("请先在「仪表盘」启动代理服务", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            return
        }

        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            snapshot.groups.forEach { g ->
                FilterChip(
                    selected = g.name == selectedGroup,
                    onClick = { onSelectGroup(g.name) },
                    label = { Text(g.name) }
                )
            }
        }

        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = search,
                onValueChange = { search = it },
                placeholder = { Text("搜节点（如 美国）再点择优") },
                singleLine = true,
                modifier = Modifier.weight(1f)
            )
            if (group != null) {
                val filteredNow = group.all.filter { search.isBlank() || it.contains(search, ignoreCase = true) }
                Button(onClick = { onPickFastest(group, filteredNow) }) {
                    Text("择优")
                }
                FilledTonalButton(onClick = { onTestAll(group) }) {
                    Text("测速")
                }
            }
        }

        if (group != null) {
            val filtered = group.all.filter { search.isBlank() || it.contains(search, ignoreCase = true) }
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(filtered) { nodeName ->
                    val isSel = nodeName == group.now
                    val node = snapshot.nodes[nodeName]
                    Card(
                        shape = RoundedCornerShape(16.dp),
                        colors = CardDefaults.cardColors(
                            containerColor = if (isSel) MaterialTheme.colorScheme.primaryContainer
                            else MaterialTheme.colorScheme.surfaceContainerLow
                        ),
                        modifier = Modifier.fillMaxWidth().clickable { onSelectNode(group.name, nodeName) }
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(14.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(nodeName, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(node?.type ?: "Proxy", style = MaterialTheme.typography.labelSmall)
                            }
                            val delayTxt = node?.delayMs?.let { "${it} ms" } ?: "未测速"
                            Text(delayTxt, style = MaterialTheme.typography.labelMedium)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RulesScreen(
    settings: AppSettings,
    apps: List<InstalledAppInfo>,
    appsLoaded: Boolean,
    onToggleApp: (String) -> Unit,
    snapshot: RuntimeSnapshot,
    onAddDomain: (String, String, String) -> Unit,
    onToggleRule: (DomainRule) -> Unit,
    onWhitelist: (Boolean) -> Unit,
    onRemoveDomain: (DomainRule) -> Unit
) {
    var tab by remember { mutableIntStateOf(0) } // 0=应用排除, 1=域名排除
    var search by remember { mutableStateOf("") }
    var showSystem by remember { mutableStateOf(false) }
    var domainInput by remember { mutableStateOf("") }
    var target by remember { mutableStateOf("DIRECT") }
    var kind by remember { mutableStateOf("domain_suffix") }

    Column(modifier = Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = tab == 0,
                onClick = { tab = 0 },
                label = { Text("应用排除 (${settings.excludedPackages.size})") }
            )
            FilterChip(
                selected = tab == 1,
                onClick = { tab = 1 },
                label = { Text("域名分流 (${settings.domainRules.size})") }
            )
        }

        if (tab == 0) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = search,
                    onValueChange = { search = it },
                    placeholder = { Text("搜索手机应用名或包名...") },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
                FilterChip(
                    selected = showSystem,
                    onClick = { showSystem = !showSystem },
                    label = { Text("系统应用") }
                )
            }

            if (!appsLoaded) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
            } else {
                val visible = remember(apps, search, showSystem, settings.excludedPackages) {
                    apps.filter { app ->
                        (showSystem || !app.isSystem || app.packageName in settings.excludedPackages) &&
                            (search.isBlank() ||
                                app.appName.contains(search, true) ||
                                app.packageName.contains(search, true))
                    }.sortedByDescending { it.packageName in settings.excludedPackages }
                }

                LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(visible, key = { it.packageName }) { app ->
                        val excluded = app.packageName in settings.excludedPackages
                        Card(
                            shape = RoundedCornerShape(16.dp),
                            colors = CardDefaults.cardColors(
                                containerColor = if (excluded) MaterialTheme.colorScheme.secondaryContainer
                                else MaterialTheme.colorScheme.surfaceContainerLow
                            )
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable { onToggleApp(app.packageName) }
                                    .padding(horizontal = 14.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                val bmp = remember(app.packageName) { app.icon?.toBitmapSafe() }
                                if (bmp != null) {
                                    Image(
                                        bitmap = bmp.asImageBitmap(),
                                        contentDescription = app.appName,
                                        modifier = Modifier.size(38.dp).clip(RoundedCornerShape(10.dp))
                                    )
                                    Spacer(Modifier.width(12.dp))
                                }
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(app.appName, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(app.packageName, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                Switch(checked = excluded, onCheckedChange = { onToggleApp(app.packageName) })
                            }
                        }
                    }
                }
            }
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("白名单 · 未匹配的请求直连", modifier = Modifier.weight(1f))
                Switch(checked = settings.whitelist, onCheckedChange = onWhitelist)
            }
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("domain_suffix" to "后缀", "domain" to "精确", "domain_keyword" to "关键词").forEach { (key, label) ->
                    FilterChip(selected = key == kind, onClick = { kind = key }, label = { Text(label) })
                }
            }
            val targets = listOf("DIRECT", "REJECT", "") + snapshot.groups.map { it.name }
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                targets.distinct().forEach { name ->
                    FilterChip(selected = name == target, onClick = { target = name },
                        label = { Text(name.ifEmpty { "跟随模式" }) })
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = domainInput,
                    onValueChange = { domainInput = it },
                    placeholder = { Text("如 baidu.com、internal.corp") },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
                Button(onClick = {
                    if (domainInput.isNotBlank()) {
                        onAddDomain(domainInput, kind, target)
                        domainInput = ""
                    }
                }) {
                    Text("添加")
                }
            }

            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(settings.domainRules) { dom ->
                    Card(shape = RoundedCornerShape(14.dp)) {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                val target = dom.target.ifBlank { if (settings.whitelist) "默认代理组" else "DIRECT" }
                                Text(dom.pattern, fontWeight = FontWeight.Medium)
                                Text(listOfNotNull(dom.label, target, if (!dom.enabled) "停用" else null)
                                    .joinToString(" · "), style = MaterialTheme.typography.labelSmall)
                                if (dom.note.isNotBlank()) Text(dom.note, style = MaterialTheme.typography.bodySmall)
                            }
                            Switch(checked = dom.enabled, onCheckedChange = { onToggleRule(dom) })
                            IconButton(onClick = { onRemoveDomain(dom) }) {
                                Icon(Icons.Rounded.Delete, contentDescription = "删除")
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ProfilesScreen(
    settings: AppSettings,
    onImport: (String, String) -> Unit,
    onSelect: (String) -> Unit,
    onRefresh: (ProfileItem) -> Unit,
    onDelete: (String) -> Unit,
    onRestore: (ProfileItem) -> Unit,
    onSetAutoUpdate: (String, Int) -> Unit
) {
    var name by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("") }

    LazyColumn(
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("导入订阅链接", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it },
                        placeholder = { Text("订阅名称（可选）") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    OutlinedTextField(
                        value = url,
                        onValueChange = { url = it },
                        placeholder = { Text("粘贴订阅链接 https://...") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    Button(
                        onClick = {
                            if (url.isNotBlank()) {
                                onImport(name, url)
                                name = ""
                                url = ""
                            }
                        },
                        modifier = Modifier.align(Alignment.End)
                    ) {
                        Text("下载并启用")
                    }
                }
            }
        }

        items(settings.profiles, key = { it.id }) { prof ->
            val active = prof.id == settings.activeProfileId
            Card(
                shape = RoundedCornerShape(20.dp),
                colors = CardDefaults.cardColors(
                    containerColor = if (active) MaterialTheme.colorScheme.primaryContainer
                    else MaterialTheme.colorScheme.surfaceContainerLow
                )
            ) {
                Column(modifier = Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(prof.name, fontWeight = FontWeight.SemiBold)
                            Text("更新于 ${prof.updatedAt}", style = MaterialTheme.typography.labelSmall)
                        }
                        Row {
                            if (!active) {
                                TextButton(onClick = { onSelect(prof.id) }) { Text("启用") }
                            }
                            if (java.io.File(prof.filePath + ".previous").isFile) {
                                IconButton(onClick = { onRestore(prof) }) {
                                    Icon(Icons.Rounded.Restore, contentDescription = "恢复上一版并暂停自动更新")
                                }
                            }
                            IconButton(onClick = { onRefresh(prof) }) {
                                Icon(Icons.Rounded.Refresh, contentDescription = "更新")
                            }
                            IconButton(onClick = { onDelete(prof.id) }) {
                                Icon(Icons.Rounded.Delete, contentDescription = "删除")
                            }
                        }
                    }

                    if (prof.totalBytes != null && prof.totalBytes > 0) {
                        val used = prof.usedBytes ?: 0L
                        val progress = (used.toFloat() / prof.totalBytes.toFloat()).coerceIn(0f, 1f)
                        LinearProgressIndicator(
                            progress = { progress },
                            modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(4.dp))
                        )
                        val exp = prof.expireTimestamp?.let {
                            SimpleDateFormat("yyyy-MM-dd", Locale.getDefault()).format(Date(it * 1000))
                        } ?: "长期有效"
                        Text(
                            text = "已用 ${formatBytes(used)} / ${formatBytes(prof.totalBytes)} · 到期 $exp",
                            style = MaterialTheme.typography.labelSmall
                        )
                    }

                    Row(
                        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text("自动更新：", style = MaterialTheme.typography.labelSmall)
                        listOf(0 to "关闭", 6 to "6h", 12 to "12h", 24 to "24h", 72 to "72h").forEach { (h, label) ->
                            FilterChip(
                                selected = prof.autoUpdateHours == h,
                                onClick = { onSetAutoUpdate(prof.id, h) },
                                label = { Text(label, style = MaterialTheme.typography.labelSmall) }
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsScreen(
    settings: AppSettings,
    updateInfo: AndroidUpdateInfo?,
    updating: Boolean,
    onUpdate: (AppSettings) -> Unit,
    onScanQrSync: () -> Unit,
    onLanUrlSync: (String) -> Unit,
    onExportBackup: () -> Unit,
    onImportBackup: () -> Unit,
    onCopyLog: () -> Unit,
    onCheckUpdate: () -> Unit,
    onDownloadUpdate: (AndroidUpdateInfo) -> Unit
) {
    var ua by remember(settings.userAgent) { mutableStateOf(settings.userAgent) }
    var lanUrl by remember { mutableStateOf("") }

    LazyColumn(
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("跨端同步与配置备份", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "请仅在可信网络扫码。同步将合并订阅、应用排除和域名分流，同名规则以导入内容为准。备份含订阅链接，请妥善保管。",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Button(onClick = onScanQrSync, modifier = Modifier.fillMaxWidth()) {
                        Icon(Icons.Rounded.QrCodeScanner, contentDescription = null)
                        Spacer(Modifier.width(8.dp))
                        Text("扫码同步电脑配置")
                    }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = lanUrl,
                            onValueChange = { lanUrl = it },
                            placeholder = { Text("或粘贴局域网同步链接 http://...") },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                        FilledTonalButton(onClick = {
                            if (lanUrl.isNotBlank()) {
                                onLanUrlSync(lanUrl)
                                lanUrl = ""
                            }
                        }) {
                            Text("拉取")
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        OutlinedButton(onClick = onExportBackup, modifier = Modifier.weight(1f)) {
                            Text("导出备份")
                        }
                        OutlinedButton(onClick = onImportBackup, modifier = Modifier.weight(1f)) {
                            Text("导入备份")
                        }
                    }
                }
            }
        }

        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column {
                            Text("关于与自动更新", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Text("当前版本 v${AppUpdater.CURRENT_VERSION}", style = MaterialTheme.typography.labelSmall)
                        }
                        FilledTonalButton(onClick = onCheckUpdate, enabled = !updating) {
                            Text("检查更新")
                        }
                    }
                    if (updateInfo != null) {
                        Surface(
                            shape = RoundedCornerShape(14.dp),
                            color = MaterialTheme.colorScheme.primaryContainer
                        ) {
                            Column(
                                modifier = Modifier.fillMaxWidth().padding(12.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                Text("发现新版本 ${updateInfo.latestVersion}", fontWeight = FontWeight.SemiBold)
                                if (updateInfo.releaseNotes.isNotBlank()) {
                                    Text(updateInfo.releaseNotes, style = MaterialTheme.typography.labelSmall)
                                }
                                if (!updateInfo.apkDownloadUrl.isNullOrBlank()) {
                                    Button(
                                        onClick = { onDownloadUpdate(updateInfo) },
                                        enabled = !updating
                                    ) {
                                        Text(if (updating) "下载中..." else "立即下载并安装更新")
                                    }
                                }
                            }
                        }
                    }
                    OutlinedButton(onClick = onCopyLog, modifier = Modifier.fillMaxWidth()) {
                        Text("一键复制诊断摘要")
                    }
                }
            }
        }

        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("外观", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text("深色模式")
                        Switch(checked = settings.darkMode, onCheckedChange = { onUpdate(settings.copy(darkMode = it)) })
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text("动态壁纸取色 (Material You)")
                        Switch(checked = settings.dynamicColor, onCheckedChange = { onUpdate(settings.copy(dynamicColor = it)) })
                    }
                }
            }
        }

        item {
            Card(shape = RoundedCornerShape(20.dp)) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("请求", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    OutlinedTextField(
                        value = ua,
                        onValueChange = { ua = it },
                        label = { Text("用户代理 (User-Agent)") },
                        placeholder = { Text("默认") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    FilledTonalButton(
                        onClick = { onUpdate(settings.copy(userAgent = ua.trim())) },
                        modifier = Modifier.align(Alignment.End)
                    ) {
                        Text("保存 User-Agent")
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text("校验 TLS 证书")
                            Text(
                                "关闭证书校验后，订阅可能遭中间人攻击。",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        Switch(checked = settings.verifyTls, onCheckedChange = { onUpdate(settings.copy(verifyTls = it)) })
                    }
                }
            }
        }
    }
}

private fun loadInstalledApps(context: Context): List<InstalledAppInfo> {
    val pm = context.packageManager
    return pm.getInstalledApplications(0)
        .filter { it.packageName != context.packageName }
        .map { info ->
            InstalledAppInfo(
                packageName = info.packageName,
                appName = pm.getApplicationLabel(info).toString(),
                isSystem = (info.flags and ApplicationInfo.FLAG_SYSTEM) != 0,
                icon = runCatching { pm.getApplicationIcon(info) }.getOrNull()
            )
        }
        .sortedBy { it.appName.lowercase() }
}

private fun Drawable.toBitmapSafe(): Bitmap? {
    return try {
        if (this is BitmapDrawable && bitmap != null) return bitmap
        val w = intrinsicWidth.coerceAtLeast(48).coerceAtMost(96)
        val h = intrinsicHeight.coerceAtLeast(48).coerceAtMost(96)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bmp)
        setBounds(0, 0, canvas.width, canvas.height)
        draw(canvas)
        bmp
    } catch (_: Exception) {
        null
    }
}
