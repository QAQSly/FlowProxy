use crate::model::{
    AppExclusionRule, AppSettings, DomainExclusionRule, DomainRuleKind, ExclusionMode,
    SmartAutoGroup,
};
use crate::routing::Scene;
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
    pub domain_rules: Option<Vec<DomainExclusionRule>>,
    #[serde(default)]
    pub app_rules: Vec<AppExclusionRule>,
    #[serde(default)]
    pub smart_groups: Vec<SmartAutoGroup>,
    #[serde(default)]
    pub exclusion_mode: Option<ExclusionMode>,
    #[serde(default)]
    pub scenes: Vec<Scene>,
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
            version: 2,
            domain_rules: Some(settings.domain_exclusions.clone()),
            app_rules: settings.app_exclusions.clone(),
            smart_groups: settings.smart_groups.clone(),
            exclusion_mode: Some(settings.exclusion_mode),
            scenes: settings.scenes.clone(),
            profiles: settings
                .profiles
                .iter()
                .filter(|p| !p.url.trim().is_empty())
                .map(|p| SyncProfileEntry {
                    name: p.name.clone(),
                    url: p.url.clone(),
                    auto_update_hours: p.auto_update_hours,
                })
                .collect(),
            excluded_domains: settings
                .domain_exclusions
                .iter()
                .filter(|r| {
                    r.enabled
                        && r.kind == DomainRuleKind::DomainSuffix
                        && (r.target.trim() == "DIRECT"
                            || (r.target.trim().is_empty()
                                && settings.exclusion_mode == ExclusionMode::Blacklist))
                })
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
    // 导入文件不应静默关闭本机证书校验。
    if let Some(mode) = payload.exclusion_mode {
        settings.exclusion_mode = mode;
    }
    let before = settings.domain_exclusions.len();
    let domains = payload.domain_rules.clone().unwrap_or_else(|| {
        payload
            .excluded_domains
            .iter()
            .filter_map(|pattern| {
                let pattern = pattern.trim().to_lowercase();
                if pattern.is_empty() {
                    return None;
                }
                Some(DomainExclusionRule {
                    id: Uuid::new_v4().to_string(),
                    pattern,
                    kind: DomainRuleKind::DomainSuffix,
                    enabled: true,
                    note: "从旧版备份导入".into(),
                    target: "DIRECT".into(),
                })
            })
            .collect()
    });
    for rule in domains {
        if let Some(existing) = settings
            .domain_exclusions
            .iter_mut()
            .find(|r| r.kind == rule.kind && r.pattern.eq_ignore_ascii_case(&rule.pattern))
        {
            if payload.domain_rules.is_some() {
                *existing = DomainExclusionRule {
                    id: existing.id.clone(),
                    ..rule
                };
            }
        } else {
            settings.domain_exclusions.push(DomainExclusionRule {
                id: Uuid::new_v4().to_string(),
                ..rule
            });
        }
    }
    for rule in &payload.app_rules {
        if let Some(existing) = settings
            .app_exclusions
            .iter_mut()
            .find(|r| r.kind == rule.kind && r.pattern.eq_ignore_ascii_case(&rule.pattern))
        {
            *existing = AppExclusionRule {
                id: existing.id.clone(),
                ..rule.clone()
            };
        } else {
            settings.app_exclusions.push(AppExclusionRule {
                id: Uuid::new_v4().to_string(),
                ..rule.clone()
            });
        }
    }
    for group in &payload.smart_groups {
        if let Some(existing) = settings
            .smart_groups
            .iter_mut()
            .find(|r| r.name == group.name)
        {
            *existing = SmartAutoGroup {
                id: existing.id.clone(),
                ..group.clone()
            };
        } else {
            settings.smart_groups.push(SmartAutoGroup {
                id: Uuid::new_v4().to_string(),
                ..group.clone()
            });
        }
    }
    for scene in &payload.scenes {
        if scene.name != Scene::PREVIOUS
            && !settings
                .scenes
                .iter()
                .any(|s| s.name.trim().eq_ignore_ascii_case(scene.name.trim()))
        {
            settings.scenes.push(scene.clone());
        }
    }
    let added_domains = settings.domain_exclusions.len() - before;
    let mut seen = std::collections::HashSet::new();
    let new_profiles: Vec<SyncProfileEntry> = payload
        .profiles
        .iter()
        .filter(|p| {
            seen.insert(p.url.trim())
                && !p.url.trim().is_empty()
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
    pub fn finished(&self) -> bool {
        self.stop_flag.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

/// 启动临时局域网同步 HTTP 服务，返回二维码矩阵与同步 URL
pub fn start_lan_sync_server(settings: &AppSettings) -> Result<LanSyncSession> {
    // 手机无需接收 Windows 进程路径或设备场景。
    let mut payload = SyncPayload::from_settings(settings);
    payload.app_rules.clear();
    payload.scenes.clear();
    let payload_json = serde_json::to_string(&payload)?;
    let token = Uuid::new_v4().simple().to_string();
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
                    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buf = [0u8; 1024];
                    if let Ok(n) = stream.read(&mut buf) {
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        if first_line
                            .split_whitespace()
                            .take(2)
                            .eq(["GET", expected_path.as_str()])
                            && !stop_clone.load(Ordering::Relaxed)
                        {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                payload_json.len(),
                                payload_json
                            );
                            if stream.write_all(resp.as_bytes()).is_ok() {
                                break;
                            }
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
        stop_clone.store(true, Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_retains_routing_semantics_and_import_is_idempotent() {
        let mut source = AppSettings::default();
        source.domain_exclusions[0].kind = DomainRuleKind::Domain;
        source.domain_exclusions[0].target = "US".into();
        source.app_exclusions[0].target = "REJECT".into();
        source.exclusion_mode = ExclusionMode::Whitelist;
        source.verify_tls = false;
        Scene::save("office", &mut source).unwrap();
        let raw = serde_json::to_string(&SyncPayload::from_settings(&source)).unwrap();
        let payload: SyncPayload = serde_json::from_str(&raw).unwrap();
        assert!(payload.excluded_domains.is_empty());
        let mut dest = AppSettings::default();
        dest.domain_exclusions.clear();
        for _ in 0..2 {
            merge_payload_into_settings(&mut dest, &payload);
        }
        assert_eq!(dest.exclusion_mode, ExclusionMode::Whitelist);
        assert_eq!(dest.domain_exclusions.len(), 1);
        assert_eq!(dest.domain_exclusions[0].target, "US");
        assert_eq!(dest.domain_exclusions[0].kind, DomainRuleKind::Domain);
        assert_eq!(dest.app_exclusions[0].target, "REJECT");
        assert_eq!(dest.scenes.len(), 1);
        assert!(dest.verify_tls);
    }

    #[test]
    fn legacy_backup_keeps_domain_suffix_direct() {
        let payload: SyncPayload =
            serde_json::from_str(r#"{"version":1,"excluded_domains":["example.org"]}"#).unwrap();
        let mut dest = AppSettings::default();
        merge_payload_into_settings(&mut dest, &payload);
        let rule = dest.domain_exclusions.last().unwrap();
        assert_eq!(rule.kind, DomainRuleKind::DomainSuffix);
        assert_eq!(rule.target, "DIRECT");
    }
}
