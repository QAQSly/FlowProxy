use crate::model::{AppSettings, DomainExclusionRule, DomainRuleKind};
use anyhow::{Context, Result, anyhow};
use qrcode::QrCode;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncProfileEntry {
    pub name: String,
    pub url: String,
    #[serde(default = "default_hours")]
    pub auto_update_hours: u32,
}

fn default_hours() -> u32 {
    24
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPayload {
    pub version: u32,
    #[serde(default)]
    pub profiles: Vec<SyncProfileEntry>,
    #[serde(default)]
    pub excluded_domains: Vec<String>,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default = "default_true")]
    pub verify_tls: bool,
}

fn default_true() -> bool {
    true
}

impl SyncPayload {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            version: 1,
            profiles: settings
                .profiles
                .iter()
                .map(|p| SyncProfileEntry {
                    name: p.name.clone(),
                    url: p.url.clone(),
                    auto_update_hours: p.auto_update_hours,
                })
                .collect(),
            excluded_domains: settings
                .domain_exclusions
                .iter()
                .filter(|r| r.enabled)
                .map(|r| r.pattern.clone())
                .collect(),
            user_agent: settings.user_agent.clone(),
            verify_tls: settings.verify_tls,
        }
    }
}

/// 将导入的 SyncPayload 合并进当前 AppSettings（返回新增的订阅列表供后台拉取）
pub fn merge_payload_into_settings(
    settings: &mut AppSettings,
    payload: &SyncPayload,
) -> (Vec<SyncProfileEntry>, usize) {
    if !payload.user_agent.trim().is_empty() {
        settings.user_agent = payload.user_agent.trim().to_string();
    }
    settings.verify_tls = payload.verify_tls;

    let mut added_domains = 0usize;
    for dom in &payload.excluded_domains {
        let clean = dom.trim().to_lowercase();
        if !clean.is_empty()
            && !settings
                .domain_exclusions
                .iter()
                .any(|r| r.pattern.eq_ignore_ascii_case(&clean))
        {
            settings.domain_exclusions.push(DomainExclusionRule {
                id: Uuid::new_v4().to_string(),
                pattern: clean,
                kind: DomainRuleKind::DomainSuffix,
                enabled: true,
                note: "从配置备份同步".to_string(),
                target: String::new(),
            });
            added_domains += 1;
        }
    }

    let new_profiles: Vec<SyncProfileEntry> = payload
        .profiles
        .iter()
        .filter(|p| {
            !p.url.trim().is_empty()
                && !settings
                    .profiles
                    .iter()
                    .any(|existing| existing.url.trim() == p.url.trim())
        })
        .cloned()
        .collect();

    (new_profiles, added_domains)
}

/// 探测本机在局域网中的 IPv4 地址
pub fn detect_lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                return addr.ip().to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

/// 生成二维码布尔矩阵（行优先），用于在 GPUI 中直接原生绘制锐利二维码
pub fn build_qr_matrix(content: &str) -> Result<(usize, Vec<bool>)> {
    let code = QrCode::new(content.as_bytes()).with_context(|| "生成二维码失败")?;
    let width = code.width();
    let mut cells = Vec::with_capacity(width * width);
    for y in 0..width {
        for x in 0..width {
            cells.push(code[(x, y)] == qrcode::Color::Dark);
        }
    }
    Ok((width, cells))
}

#[derive(Clone)]
pub struct LanSyncSession {
    pub url: String,
    pub qr_width: usize,
    pub qr_cells: Vec<bool>,
    stop_flag: Arc<AtomicBool>,
}

impl LanSyncSession {
    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

/// 启动临时局域网同步 HTTP 服务，返回二维码矩阵与同步 URL
pub fn start_lan_sync_server(settings: &AppSettings) -> Result<LanSyncSession> {
    let payload_json = serde_json::to_string_pretty(&SyncPayload::from_settings(settings))?;
    let token = Uuid::new_v4().to_string().replace('-', "")[..8].to_string();
    let listener = TcpListener::bind("0.0.0.0:0").with_context(|| "绑定局域网同步端口失败")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;

    let lan_ip = detect_lan_ip();
    let url = format!("http://{}:{}/sync?token={}", lan_ip, port, token);
    let (qr_width, qr_cells) = build_qr_matrix(&url)?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_clone = stop_flag.clone();
    let expected_path = format!("/sync?token={}", token);

    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        while !stop_clone.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 1024];
                    if let Ok(n) = stream.read(&mut buf) {
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        if first_line.contains(&expected_path) {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                payload_json.len(),
                                payload_json
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nForbidden",
                            );
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });

    Ok(LanSyncSession {
        url,
        qr_width,
        qr_cells,
        stop_flag,
    })
}

/// 导出配置备份到用户选择的 JSON 文件
pub fn export_backup_dialog(settings: &AppSettings) -> Result<Option<String>> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("导出 FlowProxy 配置备份")
        .set_file_name("flowproxy-backup.json")
        .add_filter("FlowProxy 备份", &["json"])
        .save_file()
    else {
        return Ok(None);
    };
    let json = serde_json::to_string_pretty(&SyncPayload::from_settings(settings))?;
    std::fs::write(&path, json)?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 选择并解析本地 JSON 配置备份文件
pub fn import_backup_dialog() -> Result<Option<SyncPayload>> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("导入 FlowProxy 配置备份")
        .add_filter("FlowProxy 备份", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let raw = std::fs::read_to_string(&path)?;
    let payload: SyncPayload =
        serde_json::from_str(&raw).map_err(|e| anyhow!("备份文件格式无效: {}", e))?;
    Ok(Some(payload))
}
