use crate::config::{app_data_dir, generate_runtime_config};
use crate::model::{
    AppSettings, ConnectionItem, ConnectionsSnapshot, ExitIpInfo, LogEntry, ProxyGroup, ProxyMode,
    ProxyNode, RuntimeSnapshot, SiteStatus,
};
use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

static LOCAL_API_FAST: OnceLock<reqwest::blocking::Client> = OnceLock::new();
static LOCAL_API_DELAY: OnceLock<reqwest::blocking::Client> = OnceLock::new();

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[cfg(all(feature = "embed-core", target_os = "windows"))]
const EMBEDDED_MIHOMO_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mihomo.exe.gz"));

/// 在内核解析 GEOIP 规则前准备数据库。保留用户或内核已更新的非空文件。
#[cfg(any(test, all(windows, feature = "embed-geoip")))]
fn ensure_geoip(dir: &std::path::Path, compressed: &[u8]) -> Result<()> {
    let target = dir.join("Country.mmdb");
    if target.is_file() && target.metadata()?.len() > 0 {
        return Ok(());
    }

    // 同目录临时文件保证解压失败时不会留下半个数据库。
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let mut decoder = flate2::read::GzDecoder::new(compressed);
    anyhow::ensure!(
        std::io::copy(&mut decoder, &mut tmp)? > 0,
        "GeoIP 数据库为空"
    );
    tmp.persist(target)?;
    Ok(())
}

struct ManagedChild {
    child: Mutex<Option<Child>>,
}

impl ManagedChild {
    fn stop(&self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 管理 mihomo 内核子进程与 External Controller HTTP API
#[derive(Clone)]
pub struct MihomoManager {
    inner: Arc<ManagedChild>,
}

impl MihomoManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ManagedChild {
                child: Mutex::new(None),
            }),
        }
    }

    /// 若编译时启用了 `embed-core`，自动将内置 gzip 压缩的 mihomo.exe 原子解压释放到数据目录
    pub fn ensure_embedded_core() -> Option<PathBuf> {
        #[cfg(all(feature = "embed-core", target_os = "windows"))]
        {
            use std::io::Read;
            let core_dir = app_data_dir().join("core");
            let target = core_dir.join("mihomo.exe");
            let stamp = core_dir.join("mihomo.stamp");
            let expected_stamp = format!(
                "{}:{}",
                env!("CARGO_PKG_VERSION"),
                EMBEDDED_MIHOMO_GZ.len()
            );

            let up_to_date = target.exists()
                && std::fs::read_to_string(&stamp)
                    .map(|s| s.trim() == expected_stamp)
                    .unwrap_or(false);

            if !up_to_date {
                let tmp = core_dir.join("mihomo.exe.tmp");
                let mut decoder = flate2::read::GzDecoder::new(EMBEDDED_MIHOMO_GZ);
                if let Ok(mut out) = std::fs::File::create(&tmp) {
                    let mut buf = [0u8; 64 * 1024];
                    let mut ok = true;
                    loop {
                        match decoder.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                if std::io::Write::write_all(&mut out, &buf[..n]).is_err() {
                                    ok = false;
                                    break;
                                }
                            }
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    drop(out);
                    if ok && std::fs::rename(&tmp, &target).is_ok() {
                        let _ = std::fs::write(&stamp, &expected_stamp);
                    } else {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
            }
            if target.exists() {
                return Some(target);
            }
        }
        None
    }

    /// 自动探测 mihomo 可执行文件路径
    pub fn resolve_binary(settings: &AppSettings) -> Option<PathBuf> {
        // 1. 用户自定义路径
        if !settings.mihomo_path.trim().is_empty() {
            let p = PathBuf::from(settings.mihomo_path.trim());
            if p.exists() {
                return Some(p);
            }
        }

        // 2. 当前程序同级目录或 core/ 子目录
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                for candidate in [
                    dir.join("mihomo.exe"),
                    dir.join("mihomo-windows-amd64.exe"),
                    dir.join("core").join("mihomo.exe"),
                ] {
                    if candidate.exists() {
                        return Some(candidate);
                    }
                }
            }
        }

        // 3. 当前工作目录及用户数据目录
        for candidate in [
            PathBuf::from("mihomo.exe"),
            PathBuf::from("core").join("mihomo.exe"),
            app_data_dir().join("core").join("mihomo.exe"),
        ] {
            if candidate.exists() {
                return Some(candidate);
            }
        }

        // 4. 若启用单文件内置内核，自动释放并返回
        Self::ensure_embedded_core()
    }

    /// 从 GitHub Releases 自动下载并解压最新版 Windows mihomo 内核到 %APPDATA%/FlowProxy/core/mihomo.exe
    pub fn download_latest_core() -> Result<(PathBuf, String)> {
        let client = reqwest::blocking::Client::builder()
            .user_agent("FlowProxy/0.1")
            .timeout(Duration::from_secs(120))
            .build()?;

        let rel: Value = client
            .get("https://api.github.com/repos/MetaCubeX/mihomo/releases/latest")
            .send()
            .with_context(|| "连接 GitHub Releases 失败（请检查网络）")?
            .json()?;

        let tag = rel
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("latest")
            .to_string();

        let assets = rel
            .get("assets")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("未找到发布文件列表"))?;

        let chosen = assets
            .iter()
            .find(|a| {
                a.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| {
                        n.starts_with("mihomo-windows-amd64")
                            && n.ends_with(".zip")
                            && !n.contains("go120")
                            && !n.contains("go122")
                    })
            })
            .or_else(|| {
                assets.iter().find(|a| {
                    a.get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(|n| n.starts_with("mihomo-windows-amd64") && n.ends_with(".zip"))
                })
            })
            .ok_or_else(|| anyhow!("未找到 Windows amd64 版本的 mihomo 压缩包"))?;

        let download_url = chosen
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("缺少下载地址"))?;

        let bytes = client
            .get(download_url)
            .send()
            .with_context(|| "下载 mihomo 压缩包失败")?
            .bytes()?;

        let reader = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(reader).with_context(|| "解压 mihomo.zip 失败")?;

        let target_path = app_data_dir().join("core").join("mihomo.exe");
        let mut extracted = false;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            if file.name().to_lowercase().ends_with(".exe") {
                let mut out = std::fs::File::create(&target_path)?;
                std::io::copy(&mut file, &mut out)?;
                extracted = true;
                break;
            }
        }

        if !extracted {
            return Err(anyhow!("压缩包中未找到 .exe 文件"));
        }

        Ok((target_path, tag))
    }

    pub fn core_log_path() -> PathBuf {
        app_data_dir().join("core.log")
    }

    pub fn read_last_log_line() -> Option<String> {
        let content = std::fs::read_to_string(Self::core_log_path()).ok()?;
        content
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(|s| s.to_string())
    }

    fn ensure_port_free(port: u16, label: &str) -> Result<()> {
        TcpListener::bind(("127.0.0.1", port)).map_err(|_| {
            anyhow!(
                "{} ({}) 已被其他程序占用（如 FlClash），请在「设置」中更换端口或关闭冲突软件",
                label,
                port
            )
        })?;
        Ok(())
    }

    pub fn prepare_geoip(_dir: &std::path::Path) -> Result<()> {
        #[cfg(all(windows, feature = "embed-geoip"))]
        ensure_geoip(_dir, include_bytes!(concat!(env!("OUT_DIR"), "/Country.mmdb.gz")))
            .context("无法解压内置 GeoIP 数据库 Country.mmdb")?;
        Ok(())
    }

    /// 启动 mihomo 内核
    pub fn start(&self, settings: &AppSettings) -> Result<()> {
        self.stop();

        Self::ensure_port_free(settings.mixed_port, "混合代理端口")?;
        Self::ensure_port_free(settings.controller_port, "控制 API 端口")?;

        let bin = Self::resolve_binary(settings).ok_or_else(|| {
            anyhow!(
                "未找到 mihomo.exe 内核。请将 mihomo.exe 放到 {} 或在「设置」中一键下载",
                app_data_dir().join("core").display()
            )
        })?;

        let config_path = generate_runtime_config(settings)?;
        let work_dir = app_data_dir();

        Self::prepare_geoip(&work_dir)?;

        let log_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(Self::core_log_path())
            .ok();

        let stdout = log_file
            .as_ref()
            .and_then(|f| f.try_clone().ok())
            .map(Stdio::from)
            .unwrap_or_else(Stdio::null);
        let stderr = log_file.map(Stdio::from).unwrap_or_else(Stdio::null);

        let mut cmd = Command::new(&bin);
        cmd.arg("-d")
            .arg(&work_dir)
            .arg("-f")
            .arg(&config_path)
            .stdout(stdout)
            .stderr(stderr);

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let child = cmd
            .spawn()
            .with_context(|| format!("启动 mihomo 失败: {}", bin.display()))?;

        if let Ok(mut guard) = self.inner.child.lock() {
            *guard = Some(child);
        }

        Ok(())
    }

    /// 停止 mihomo 内核
    pub fn stop(&self) {
        self.inner.stop();
    }

    pub fn is_child_running(&self) -> bool {
        if let Ok(mut guard) = self.inner.child.lock() {
            if let Some(child) = guard.as_mut() {
                return matches!(child.try_wait(), Ok(None));
            }
        }
        false
    }

    /// 复用本机 127.0.0.1 控制端口专用的全局 HTTP 连接池（禁用系统代理，避免每次轮询重建 Client）
    fn local_api_client(timeout_secs: u64) -> Result<&'static reqwest::blocking::Client> {
        if timeout_secs >= 5 {
            Ok(LOCAL_API_DELAY.get_or_init(|| {
                reqwest::blocking::Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(6))
                    .build()
                    .expect("build local delay http client")
            }))
        } else {
            Ok(LOCAL_API_FAST.get_or_init(|| {
                reqwest::blocking::Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(3))
                    .build()
                    .expect("build local fast http client")
            }))
        }
    }

    /// 重新生成 runtime_config.yaml 并热重载 mihomo（无需重启进程）
    pub fn reload_config(&self, settings: &AppSettings) -> Result<()> {
        let config_path = generate_runtime_config(settings)?;
        let url = format!(
            "http://127.0.0.1:{}/configs?force=true",
            settings.controller_port
        );
        let client = Self::local_api_client(5)?;

        let body = serde_json::json!({
            "path": config_path.to_string_lossy().to_string()
        });

        let resp = client.put(&url).json(&body).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("热重载失败，状态码: {}", resp.status()));
        }
        Ok(())
    }

    /// 切换运行模式 (rule / global / direct)
    pub fn set_mode(controller_port: u16, mode: ProxyMode) -> Result<()> {
        let url = format!("http://127.0.0.1:{}/configs", controller_port);
        let client = Self::local_api_client(3)?;
        let body = serde_json::json!({ "mode": mode.as_mihomo_str() });
        let resp = client.patch(&url).json(&body).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("切换模式失败: {}", resp.status()));
        }
        Ok(())
    }

    /// 切换指定代理组的当前节点
    pub fn select_proxy(controller_port: u16, group: &str, proxy_name: &str) -> Result<()> {
        let encoded_group = urlencoding::encode(group);
        let url = format!(
            "http://127.0.0.1:{}/proxies/{}",
            controller_port, encoded_group
        );
        let client = Self::local_api_client(3)?;
        let body = serde_json::json!({ "name": proxy_name });
        let resp = client.put(&url).json(&body).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("切换节点失败: {}", resp.status()));
        }
        Ok(())
    }

    /// 测试单个节点的延迟（毫秒）
    pub fn test_node_delay(controller_port: u16, proxy_name: &str) -> Result<u32> {
        let encoded = urlencoding::encode(proxy_name);
        let url = format!(
            "http://127.0.0.1:{}/proxies/{}/delay?timeout=5000&url=http://www.gstatic.com/generate_204",
            controller_port, encoded
        );
        let client = Self::local_api_client(6)?;
        let resp = client.get(&url).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("测速超时或失败"));
        }
        let json: Value = resp.json()?;
        let delay = json
            .get("delay")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| anyhow!("无效测速响应"))?;
        Ok(delay as u32)
    }

    /// 拉取当前内核状态、版本、所有代理组和节点信息
    pub fn fetch_snapshot(controller_port: u16) -> RuntimeSnapshot {
        let client = match Self::local_api_client(2) {
            Ok(c) => c,
            Err(e) => {
                return RuntimeSnapshot {
                    last_error: Some(e.to_string()),
                    ..Default::default()
                };
            }
        };

        let ver_url = format!("http://127.0.0.1:{}/version", controller_port);
        let version = match client.get(&ver_url).send() {
            Ok(resp) if resp.status().is_success() => resp
                .json::<Value>()
                .ok()
                .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "mihomo".to_string()),
            _ => {
                return RuntimeSnapshot {
                    core_running: false,
                    ..Default::default()
                };
            }
        };

        let proxies_url = format!("http://127.0.0.1:{}/proxies", controller_port);
        let mut groups = Vec::new();
        let mut nodes = HashMap::new();

        if let Ok(resp) = client.get(&proxies_url).send() {
            if let Ok(json) = resp.json::<Value>() {
                if let Some(map) = json.get("proxies").and_then(|v| v.as_object()) {
                    for (name, item) in map {
                        let ptype = item
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Unknown")
                            .to_string();

                        let delay_ms = item
                            .get("history")
                            .and_then(|v| v.as_array())
                            .and_then(|arr| arr.last())
                            .and_then(|entry| entry.get("delay"))
                            .and_then(|d| d.as_u64())
                            .and_then(|d| if d > 0 { Some(d as u32) } else { None });

                        nodes.insert(
                            name.clone(),
                            ProxyNode {
                                name: name.clone(),
                                node_type: ptype.clone(),
                                delay_ms,
                            },
                        );

                        if let Some(all_arr) = item.get("all").and_then(|v| v.as_array()) {
                            if name != "GLOBAL" {
                                let all = all_arr
                                    .iter()
                                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                    .collect();
                                let now = item
                                    .get("now")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                groups.push(ProxyGroup {
                                    name: name.clone(),
                                    group_type: ptype,
                                    now,
                                    all,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 优先将可手动选择的 Selector 代理组排在前面，方便打开节点页直接选节点
        groups.sort_by(|a, b| {
            let a_sel = a.group_type.eq_ignore_ascii_case("Selector");
            let b_sel = b.group_type.eq_ignore_ascii_case("Selector");
            b_sel.cmp(&a_sel).then_with(|| a.name.cmp(&b.name))
        });

        RuntimeSnapshot {
            core_running: true,
            core_version: version,
            groups,
            nodes,
            up_bytes_per_sec: 0,
            down_bytes_per_sec: 0,
            last_error: None,
        }
    }

    /// 拉取当前所有活跃连接与总流量统计（抓包/请求概览）
    pub fn fetch_connections(controller_port: u16) -> Result<ConnectionsSnapshot> {
        let url = format!("http://127.0.0.1:{}/connections", controller_port);
        let client = Self::local_api_client(2)?;
        let resp = client.get(&url).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("获取连接列表失败: {}", resp.status()));
        }
        let json: Value = resp.json()?;

        let upload_total = json
            .get("uploadTotal")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let download_total = json
            .get("downloadTotal")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);

        let mut connections = Vec::new();
        if let Some(arr) = json.get("connections").and_then(|v| v.as_array()) {
            for item in arr {
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let meta = item.get("metadata");
                let host_raw = meta
                    .and_then(|m| m.get("host"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let dst_ip = meta
                    .and_then(|m| m.get("destinationIP"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let dst_port = meta
                    .and_then(|m| m.get("destinationPort"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let base_host = if !host_raw.is_empty() {
                    host_raw
                } else {
                    dst_ip
                };
                let host = if dst_port.is_empty() {
                    base_host.to_string()
                } else {
                    format!("{}:{}", base_host, dst_port)
                };

                let network = meta
                    .and_then(|m| m.get("network"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("tcp")
                    .to_uppercase();
                let inbound_type = meta
                    .and_then(|m| m.get("type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string();
                let src_ip = meta
                    .and_then(|m| m.get("sourceIP"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let src_port = meta
                    .and_then(|m| m.get("sourcePort"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let source_addr = if src_port.is_empty() {
                    src_ip.to_string()
                } else {
                    format!("{}:{}", src_ip, src_port)
                };
                let process = meta
                    .and_then(|m| m.get("process"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let process_path = meta
                    .and_then(|m| m.get("processPath"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let rule = item
                    .get("rule")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let rule_payload = item
                    .get("rulePayload")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let start_time = item
                    .get("start")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let chains = item
                    .get("chains")
                    .and_then(|v| v.as_array())
                    .map(|c| {
                        c.iter()
                            .rev()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let upload = item.get("upload").and_then(|v| v.as_u64()).unwrap_or(0);
                let download = item.get("download").and_then(|v| v.as_u64()).unwrap_or(0);

                connections.push(ConnectionItem {
                    id,
                    host,
                    network,
                    inbound_type,
                    source_addr,
                    destination_ip: dst_ip.to_string(),
                    destination_port: dst_port.to_string(),
                    process,
                    process_path,
                    rule,
                    rule_payload,
                    chains,
                    start_time,
                    upload,
                    download,
                });
            }
        }

        // 最新/流量最大的优先显示
        connections.reverse();

        Ok(ConnectionsSnapshot {
            upload_total,
            download_total,
            connections,
        })
    }

    /// 断开单条活跃连接
    pub fn close_connection(controller_port: u16, id: &str) -> Result<()> {
        let encoded = urlencoding::encode(id);
        let url = format!("http://127.0.0.1:{}/connections/{}", controller_port, encoded);
        let client = Self::local_api_client(3)?;
        let resp = client.delete(&url).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("断开单条连接失败: {}", resp.status()));
        }
        Ok(())
    }

    /// 断开当前所有活跃连接
    pub fn close_all_connections(controller_port: u16) -> Result<()> {
        let url = format!("http://127.0.0.1:{}/connections", controller_port);
        let client = Self::local_api_client(3)?;
        let resp = client.delete(&url).send()?;
        if !resp.status().is_success() {
            return Err(anyhow!("断开连接失败: {}", resp.status()));
        }
        Ok(())
    }

    /// 并发检测常用网站连通性与延迟（内核运行时走本机 mixed-port 代理实测）
    pub fn check_sites_connectivity(
        proxy_port: u16,
        use_proxy: bool,
        sites: Vec<SiteStatus>,
    ) -> Vec<SiteStatus> {
        let mut handles = Vec::with_capacity(sites.len());
        for site in sites {
            handles.push(std::thread::spawn(move || {
                let mut builder = reqwest::blocking::Client::builder()
                    .no_proxy()
                    .user_agent(concat!("Mozilla/5.0 FlowProxy/", env!("CARGO_PKG_VERSION")))
                    .timeout(Duration::from_secs(5));
                if use_proxy {
                    if let Ok(p) = reqwest::Proxy::all(format!("http://127.0.0.1:{}", proxy_port)) {
                        builder = builder.proxy(p);
                    }
                }
                let start = std::time::Instant::now();
                let res = builder.build().and_then(|c| c.get(&site.url).send());
                match res {
                    Ok(resp) if resp.status().is_success() => SiteStatus {
                        ok: Some(true),
                        reason: None,
                        latency_ms: Some(start.elapsed().as_millis() as u32),
                        ..site
                    },
                    failure => SiteStatus {
                        reason: Some(match failure {
                            Ok(response) => crate::diagnostics::http_status(response.status().as_u16()),
                            Err(error) if error.is_timeout() => "连接超时".into(),
                            Err(error) if error.is_connect() => "连接失败".into(),
                            _ => "请求失败".into(),
                        }),
                        ok: Some(false),
                        latency_ms: None,
                        ..site
                    },
                }
            }));
        }
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    }

    /// 查询当前出口 IP 与归属地（内核运行时走本机 mixed-port 代理）
    pub fn fetch_exit_ip(proxy_port: u16, use_proxy: bool) -> Result<ExitIpInfo> {
        let mut builder = reqwest::blocking::Client::builder()
            .user_agent("FlowProxy/0.2")
            .timeout(Duration::from_secs(6));
        if use_proxy {
            let p = reqwest::Proxy::all(format!("http://127.0.0.1:{}", proxy_port))?;
            builder = builder.proxy(p);
        }
        let client = builder.build()?;
        let json: Value = client
            .get("http://ip-api.com/json/?lang=zh-CN")
            .send()?
            .json()?;

        let ip = json
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("未知")
            .to_string();
        let country = json
            .get("country")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let city = json.get("city").and_then(|v| v.as_str()).unwrap_or("");
        let location = if !country.is_empty() && !city.is_empty() {
            format!("{} · {}", country, city)
        } else if !country.is_empty() {
            country.to_string()
        } else {
            "未知地区".to_string()
        };
        let isp = json
            .get("isp")
            .and_then(|v| v.as_str())
            .unwrap_or("未知运营商")
            .to_string();

        Ok(ExitIpInfo { ip, location, isp })
    }

    /// 读取并解析最近 N 条内核日志
    pub fn read_recent_logs(max_lines: usize) -> Vec<LogEntry> {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut file) = std::fs::File::open(Self::core_log_path()) else { return vec![] };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let start = len.saturating_sub(256 * 1024);
        if file.seek(SeekFrom::Start(start)).is_err() { return vec![]; }
        let mut bytes = Vec::new();
        if file.take(256 * 1024).read_to_end(&mut bytes).is_err() { return vec![]; }
        String::from_utf8_lossy(&bytes).lines().rev().take(max_lines)
            .map(|line| parse_log_line(line))
            .collect()
    }
}

fn parse_log_line(line: &str) -> LogEntry {
    let time = extract_kv(line, "time=")
        .map(|s| {
            // 只保留 HH:MM:SS 部分，界面更干净
            if let Some(idx) = s.find('T') {
                s[idx + 1..].chars().take(8).collect()
            } else {
                s
            }
        })
        .unwrap_or_default();
    let level = extract_kv(line, "level=")
        .unwrap_or_else(|| "info".to_string())
        .to_uppercase();
    let message = extract_kv(line, "msg=").unwrap_or_else(|| line.to_string());
    LogEntry {
        level,
        time,
        message,
    }
}

fn extract_kv(line: &str, key: &str) -> Option<String> {
    let start = line.find(key)? + key.len();
    let rest = &line[start..];
    if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        Some(after_quote[..end].to_string())
    } else {
        let end = rest.find(' ').unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load_settings;

    #[test]
    fn geoip_seeds_missing_or_empty_database_and_preserves_updates() -> Result<()> {
        use std::io::Write;

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Country.mmdb");
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(b"bundled")?;
        let data = encoder.finish()?;

        ensure_geoip(dir.path(), &data)?;
        assert_eq!(std::fs::read(&path)?, b"bundled");
        std::fs::write(&path, b"")?;
        ensure_geoip(dir.path(), &data)?;
        assert_eq!(std::fs::read(&path)?, b"bundled");
        std::fs::write(&path, b"updated")?;
        ensure_geoip(dir.path(), &data)?;
        assert_eq!(std::fs::read(&path)?, b"updated");
        Ok(())
    }

    #[test]
    fn geoip_does_not_publish_partial_database() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(ensure_geoip(dir.path(), b"bad gzip").is_err());
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[test]
    #[ignore]
    fn e2e_local_mihomo_fetch_proxies() {
        let mut settings = load_settings();
        // 使用临时端口避免打扰用户正在运行的端口
        settings.mixed_port = 27899;
        settings.controller_port = 29099;

        let mgr = MihomoManager::new();
        // 模拟 UI 后台任务克隆 MihomoManager 后 drop，确保不会误杀内核
        {
            let cloned = mgr.clone();
            cloned.start(&settings).expect("mihomo start failed");
        }
        assert!(mgr.is_child_running(), "dropping cloned MihomoManager must not kill child");

        let mut snap = RuntimeSnapshot::default();
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(200));
            snap = MihomoManager::fetch_snapshot(settings.controller_port);
            if snap.core_running {
                break;
            }
        }
        mgr.stop();

        println!(
            "E2E RESULT: core_running={}, version={}, groups={}, nodes={}",
            snap.core_running,
            snap.core_version,
            snap.groups.len(),
            snap.nodes.len()
        );
        for g in &snap.groups {
            println!("  Group [{}] ({}) -> now='{}', count={}", g.name, g.group_type, g.now, g.all.len());
        }
        assert!(snap.core_running, "mihomo failed to respond on controller port");
        assert!(!snap.groups.is_empty(), "expected non-empty proxy groups");
    }
}
