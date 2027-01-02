use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    Rule,
    Global,
    Direct,
}

impl ProxyMode {
    pub fn as_mihomo_str(&self) -> &'static str {
        match self {
            ProxyMode::Rule => "rule",
            ProxyMode::Global => "global",
            ProxyMode::Direct => "direct",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ProxyMode::Rule => "规则模式",
            ProxyMode::Global => "全局模式",
            ProxyMode::Direct => "直连模式",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            ProxyMode::Rule => "按分流规则与应用排除项智能路由",
            ProxyMode::Global => "除应用排除项外全部走代理",
            ProxyMode::Direct => "所有流量直接连接，不经过代理",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppRuleKind {
    /// 匹配进程名，例如 WeChat.exe -> PROCESS-NAME,WeChat.exe,DIRECT
    ProcessName,
    /// 匹配完整可执行文件路径 -> PROCESS-PATH,C:\...\app.exe,DIRECT
    ProcessPath,
    /// 匹配整个目录 -> PROCESS-PATH-REGEX,^C:\\Program Files\\Steam\\.*,DIRECT
    Directory,
}

impl AppRuleKind {
    pub fn label(&self) -> &'static str {
        match self {
            AppRuleKind::ProcessName => "进程名",
            AppRuleKind::ProcessPath => "精确路径",
            AppRuleKind::Directory => "整个目录",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExclusionMode {
    /// 黑名单：列表中的应用直连（排除代理）
    Blacklist,
    /// 白名单：仅列表中的应用走规则/代理，其余直连（高级）
    Whitelist,
}

impl Default for ExclusionMode {
    fn default() -> Self {
        ExclusionMode::Blacklist
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainRuleKind {
    /// 域名后缀匹配，例如 baidu.com -> DOMAIN-SUFFIX,baidu.com,DIRECT
    DomainSuffix,
    /// 精确域名匹配，例如 api.example.com -> DOMAIN,api.example.com,DIRECT
    Domain,
    /// 域名关键词匹配，例如 internal -> DOMAIN-KEYWORD,internal,DIRECT
    DomainKeyword,
}

impl DomainRuleKind {
    pub fn label(&self) -> &'static str {
        match self {
            DomainRuleKind::DomainSuffix => "域名后缀",
            DomainRuleKind::Domain => "精确域名",
            DomainRuleKind::DomainKeyword => "关键词",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainExclusionRule {
    pub id: String,
    pub pattern: String,
    pub kind: DomainRuleKind,
    pub enabled: bool,
    pub note: String,
    /// 自定义目标出口（空字符串表示跟随默认黑/白名单行为；可填 DIRECT / REJECT / 智能择优组 / 策略组 / 节点名）
    #[serde(default)]
    pub target: String,
}

impl DomainExclusionRule {
    pub fn resolved_target<'a>(&'a self, default_target: &'a str) -> &'a str {
        let t = self.target.trim();
        if t.is_empty() { default_target } else { t }
    }

    pub fn to_mihomo_rule(&self, target: &str) -> String {
        let p = self.pattern.trim();
        match self.kind {
            DomainRuleKind::DomainSuffix => format!("DOMAIN-SUFFIX,{},{}", p, target),
            DomainRuleKind::Domain => format!("DOMAIN,{},{}", p, target),
            DomainRuleKind::DomainKeyword => format!("DOMAIN-KEYWORD,{},{}", p, target),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartAutoGroup {
    pub id: String,
    pub name: String,
    /// 包含关键词（逗号或竖线分隔，留空表示匹配全部节点），如 "美国,US,洛杉矶"
    pub include_keywords: String,
    /// 排除关键词（逗号或竖线分隔），如 "剩余,到期,官网"
    #[serde(default)]
    pub exclude_keywords: String,
    /// 自动测速间隔（秒）
    #[serde(default = "default_interval")]
    pub interval_secs: u32,
    /// 切换容差（ms）
    #[serde(default = "default_tolerance")]
    pub tolerance_ms: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_interval() -> u32 {
    180
}

fn default_tolerance() -> u32 {
    50
}

impl SmartAutoGroup {
    pub fn matches_node(&self, node_name: &str) -> bool {
        let lower = node_name.to_lowercase();
        let inc: Vec<String> = self
            .include_keywords
            .split([',', '，', '|', ' '])
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if !inc.is_empty() && !inc.iter().any(|k| lower.contains(k)) {
            return false;
        }
        let exc: Vec<String> = self
            .exclude_keywords
            .split([',', '，', '|', ' '])
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if exc.iter().any(|k| lower.contains(k)) {
            return false;
        }
        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppExclusionRule {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub kind: AppRuleKind,
    pub enabled: bool,
    pub note: String,
    /// 自定义目标出口（空字符串表示跟随默认黑/白名单行为；可填 DIRECT / REJECT / 智能择优组 / 策略组 / 节点名）
    #[serde(default)]
    pub target: String,
}

impl AppExclusionRule {
    pub fn resolved_target<'a>(&'a self, default_target: &'a str) -> &'a str {
        let t = self.target.trim();
        if t.is_empty() { default_target } else { t }
    }

    /// 生成 mihomo 兼容的规则字符串
    pub fn to_mihomo_rule(&self, target: &str) -> String {
        match self.kind {
            AppRuleKind::ProcessName => format!("PROCESS-NAME,{},{}", self.pattern.trim(), target),
            AppRuleKind::ProcessPath => format!("PROCESS-PATH,{},{}", self.pattern.trim(), target),
            AppRuleKind::Directory => {
                let normalized = self.pattern.trim().trim_end_matches(['\\', '/']);
                let escaped = escape_regex_path(normalized);
                format!("PROCESS-PATH-REGEX,^{}[\\\\/].*,{}", escaped, target)
            }
        }
    }
}

fn escape_regex_path(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '\\' | '.' | '+' | '*' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn default_profile_update_hours() -> u32 {
    24
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileItem {
    pub id: String,
    pub name: String,
    pub url: String,
    pub file_path: String,
    pub updated_at: String,
    pub node_count: usize,
    #[serde(default)]
    pub used_bytes: Option<u64>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub expire_timestamp: Option<i64>,
    #[serde(default)]
    pub updated_timestamp: i64,
    #[serde(default = "default_profile_update_hours")]
    pub auto_update_hours: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedColor {
    Indigo,
    Teal,
    Blue,
    Violet,
    Rose,
}

impl SeedColor {
    pub fn all() -> &'static [SeedColor] {
        &[
            SeedColor::Indigo,
            SeedColor::Blue,
            SeedColor::Teal,
            SeedColor::Violet,
            SeedColor::Rose,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            SeedColor::Indigo => "靛蓝",
            SeedColor::Blue => "谷歌蓝",
            SeedColor::Teal => "青碧",
            SeedColor::Violet => "紫罗兰",
            SeedColor::Rose => "玫瑰粉",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_log_level() -> String {
    "info".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub dark_mode: bool,
    pub seed_color: SeedColor,
    pub mixed_port: u16,
    pub controller_port: u16,
    pub proxy_mode: ProxyMode,
    pub system_proxy: bool,
    pub tun_enabled: bool,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub allow_lan: bool,
    #[serde(default)]
    pub ipv6: bool,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    pub mihomo_path: String,
    pub bypass_domains: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default = "default_true")]
    pub verify_tls: bool,
    #[serde(default)]
    pub sub_auto_update_hours: u32,
    pub active_profile_id: Option<String>,
    pub exclusion_mode: ExclusionMode,
    pub profiles: Vec<ProfileItem>,
    pub app_exclusions: Vec<AppExclusionRule>,
    #[serde(default)]
    pub domain_exclusions: Vec<DomainExclusionRule>,
    #[serde(default)]
    pub smart_groups: Vec<SmartAutoGroup>,
    #[serde(default)]
    pub scenes: Vec<crate::routing::Scene>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            seed_color: SeedColor::Indigo,
            mixed_port: 7890,
            controller_port: 9097,
            proxy_mode: ProxyMode::Rule,
            system_proxy: false,
            tun_enabled: false,
            auto_start: false,
            allow_lan: false,
            ipv6: false,
            log_level: "info".to_string(),
            mihomo_path: String::new(),
            bypass_domains: "localhost;127.*;10.*;172.16.*;192.168.*;<local>".to_string(),
            user_agent: String::new(),
            verify_tls: true,
            sub_auto_update_hours: 24,
            active_profile_id: None,
            exclusion_mode: ExclusionMode::Blacklist,
            profiles: Vec::new(),
            app_exclusions: vec![
                AppExclusionRule {
                    id: "preset-wechat".to_string(),
                    name: "微信 (WeChat)".to_string(),
                    pattern: "WeChat.exe".to_string(),
                    kind: AppRuleKind::ProcessName,
                    enabled: true,
                    note: "常用国内通讯软件直连".to_string(),
                    target: String::new(),
                },
                AppExclusionRule {
                    id: "preset-qq".to_string(),
                    name: "QQ".to_string(),
                    pattern: "QQ.exe".to_string(),
                    kind: AppRuleKind::ProcessName,
                    enabled: true,
                    note: "常用国内通讯软件直连".to_string(),
                    target: String::new(),
                },
                AppExclusionRule {
                    id: "preset-thunder".to_string(),
                    name: "迅雷下载".to_string(),
                    pattern: "Thunder.exe".to_string(),
                    kind: AppRuleKind::ProcessName,
                    enabled: false,
                    note: "大流量下载避免消耗节点流量".to_string(),
                    target: String::new(),
                },
            ],
            domain_exclusions: vec![
                DomainExclusionRule {
                    id: "preset-local".to_string(),
                    pattern: "local".to_string(),
                    kind: DomainRuleKind::DomainSuffix,
                    enabled: true,
                    note: "局域网本地域名直连".to_string(),
                    target: String::new(),
                },
            ],
            smart_groups: Vec::new(),
            scenes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunningProcess {
    pub name: String,
    pub path: String,
    pub pid: u32,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ProxyNode {
    pub name: String,
    pub node_type: String,
    pub delay_ms: Option<u32>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ProxyGroup {
    pub name: String,
    pub group_type: String,
    pub now: String,
    pub all: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct RuntimeSnapshot {
    pub core_running: bool,
    pub core_version: String,
    pub groups: Vec<ProxyGroup>,
    pub nodes: HashMap<String, ProxyNode>,
    pub up_bytes_per_sec: u64,
    pub down_bytes_per_sec: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionItem {
    pub id: String,
    pub host: String,
    pub network: String,
    pub inbound_type: String,
    pub source_addr: String,
    pub destination_ip: String,
    pub destination_port: String,
    pub process: String,
    pub process_path: String,
    pub rule: String,
    pub rule_payload: String,
    pub chains: Vec<String>,
    pub start_time: String,
    pub upload: u64,
    pub download: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionsSnapshot {
    pub upload_total: u64,
    pub download_total: u64,
    pub connections: Vec<ConnectionItem>,
}

#[derive(Debug, Clone)]
pub struct SiteStatus {
    pub name: String,
    pub url: String,
    pub ok: Option<bool>,
    pub reason: Option<String>,
    pub latency_ms: Option<u32>,
}

impl SiteStatus {
    pub fn default_sites() -> Vec<Self> {
        vec![
            Self {
                name: "Google".into(),
                url: "https://www.google.com/generate_204".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
            Self {
                name: "GitHub".into(),
                url: "https://github.com".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
            Self {
                name: "YouTube".into(),
                url: "https://www.youtube.com/generate_204".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
            Self {
                name: "ChatGPT".into(),
                url: "https://chatgpt.com".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
            Self {
                name: "Cloudflare".into(),
                url: "https://1.1.1.1/cdn-cgi/trace".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
            Self {
                name: "Bilibili".into(),
                url: "https://www.bilibili.com".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
            Self {
                name: "Baidu".into(),
                url: "https://www.baidu.com".into(),
                ok: None,
                reason: None,
                latency_ms: None,
            },
        ]
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExitIpInfo {
    pub ip: String,
    pub location: String,
    pub isp: String,
}

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub download_url: Option<String>,
    pub digest: Option<String>,
    pub html_url: String,
    pub release_notes: String,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub level: String,
    pub time: String,
    pub message: String,
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ports_and_saved_overrides() {
        let mut settings = AppSettings::default();
        assert_eq!((settings.mixed_port, settings.controller_port), (7890, 9097));
        settings.mixed_port = 17890;
        let json = serde_json::to_string(&settings).unwrap();
        let saved: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!((saved.mixed_port, saved.controller_port), (17890, 9097));
    }

    #[test]
    fn test_app_exclusion_rule_generation() {
        let r1 = AppExclusionRule {
            id: "1".into(),
            name: "WeChat".into(),
            pattern: "WeChat.exe".into(),
            kind: AppRuleKind::ProcessName,
            enabled: true,
            note: String::new(),
            target: String::new(),
        };
        assert_eq!(
            r1.to_mihomo_rule(r1.resolved_target("DIRECT")),
            "PROCESS-NAME,WeChat.exe,DIRECT"
        );

        let r2 = AppExclusionRule {
            id: "2".into(),
            name: "Steam".into(),
            pattern: r"C:\Program Files (x86)\Steam\".into(),
            kind: AppRuleKind::Directory,
            enabled: true,
            note: String::new(),
            target: " REJECT ".into(),
        };
        assert_eq!(
            r2.to_mihomo_rule(r2.resolved_target("DIRECT")),
            r"PROCESS-PATH-REGEX,^C:\\Program Files \(x86\)\\Steam[\\/].*,REJECT"
        );
    }
}
