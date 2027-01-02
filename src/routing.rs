use crate::model::{
    AppExclusionRule, AppSettings, ConnectionItem, DomainExclusionRule, ExclusionMode, ProxyMode,
    SmartAutoGroup,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A scene changes routing only. The active subscription, credentials, system
/// proxy, TUN and controller settings always belong to the current device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub proxy_mode: ProxyMode,
    pub exclusion_mode: ExclusionMode,
    pub app_exclusions: Vec<AppExclusionRule>,
    pub domain_exclusions: Vec<DomainExclusionRule>,
    pub smart_groups: Vec<SmartAutoGroup>,
}

impl Scene {
    pub const PREVIOUS: &'static str = "切换前的分流配置";

    pub fn capture(name: &str, settings: &AppSettings) -> Self {
        Self {
            name: name.trim().into(),
            proxy_mode: settings.proxy_mode,
            exclusion_mode: settings.exclusion_mode,
            app_exclusions: settings.app_exclusions.clone(),
            domain_exclusions: settings.domain_exclusions.clone(),
            smart_groups: settings.smart_groups.clone(),
        }
    }

    pub fn save(name: &str, settings: &mut AppSettings) -> Result<()> {
        let name = name.trim();
        ensure!(
            (1..=32).contains(&name.chars().count()),
            "场景名应为 1 至 32 个字符"
        );
        ensure!(
            name != Self::PREVIOUS
                && !settings
                    .scenes
                    .iter()
                    .any(|s| s.name.trim().eq_ignore_ascii_case(name)),
            "场景名已占用，请换一个名称"
        );
        settings.scenes.push(Self::capture(name, settings));
        Ok(())
    }

    pub fn apply(&self, settings: &mut AppSettings) {
        // Keep one undo checkpoint, even when the previous rules had never been saved.
        let previous = Self::capture(Self::PREVIOUS, settings);
        settings.scenes.retain(|s| s.name != Self::PREVIOUS);
        settings.scenes.push(previous);
        settings.proxy_mode = self.proxy_mode;
        settings.exclusion_mode = self.exclusion_mode;
        settings.app_exclusions.clone_from(&self.app_exclusions);
        settings
            .domain_exclusions
            .clone_from(&self.domain_exclusions);
        settings.smart_groups.clone_from(&self.smart_groups);
    }
}

// Keep the last 12 observations per subscription and node. A timeout is still
// an observation and must not be discarded when estimating reliability.
const WINDOW: usize = 12;
const WEEK: i64 = 7 * 86400;
const SWITCH_MARGIN: f64 = 3.0;

#[derive(Clone, Serialize, Deserialize)]
struct Sample {
    time: i64,
    ms: Option<u32>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NodeHistory(HashMap<String, HashMap<String, Vec<Sample>>>);

#[derive(Debug)]
pub struct Quality {
    pub score: f64,
    pub success: f64,
    pub mean: f64,
    pub jitter: f64,
    pub samples: Vec<Option<u32>>,
}

impl NodeHistory {
    pub fn load() -> Self {
        let path = crate::config::app_data_dir().join("node_history.json");
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let dir = crate::config::app_data_dir();
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.persist(dir.join("node_history.json"))?;
        Ok(())
    }

    pub fn record(&mut self, profile: &str, samples: &[(String, Option<u32>)], now: i64) {
        self.0.retain(|_, nodes| {
            nodes.retain(|_, window| {
                window.retain(|s| s.time >= now - WEEK && s.time <= now);
                !window.is_empty()
            });
            !nodes.is_empty()
        });
        let nodes = self.0.entry(profile.into()).or_default();
        for (name, ms) in samples {
            let window = nodes.entry(name.clone()).or_default();
            window.push(Sample {
                time: now,
                ms: ms.filter(|v| *v > 0),
            });
            window.drain(..window.len().saturating_sub(WINDOW));
        }
    }

    pub fn quality(&self, profile: &str, name: &str, now: i64) -> Option<Quality> {
        let samples: Vec<_> = self
            .0
            .get(profile)?
            .get(name)?
            .iter()
            .filter(|s| s.time >= now - WEEK && s.time <= now)
            .map(|s| s.ms)
            .collect();
        if samples.is_empty() {
            return None;
        }
        let delays: Vec<_> = samples.iter().flatten().copied().map(f64::from).collect();
        let success = delays.len() as f64 / samples.len() as f64;
        let mean = delays.iter().sum::<f64>() / delays.len().max(1) as f64;
        let jitter = delays.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>()
            / delays.len().saturating_sub(1).max(1) as f64;
        let score = if delays.is_empty() {
            0.0
        } else {
            50.0 * success + 35.0 / (1.0 + mean / 160.0) + 15.0 / (1.0 + jitter / 60.0)
        };
        Some(Quality {
            score,
            success,
            mean,
            jitter,
            samples,
        })
    }

    /// Only a successful probe in *this* round may win, even for the incumbent.
    pub fn choose(
        &self,
        profile: &str,
        samples: &[(String, Option<u32>)],
        current: &str,
        now: i64,
    ) -> Option<(String, f64)> {
        let mut best: Option<(String, f64)> = None;
        let mut incumbent = None;
        for (name, ms) in samples {
            if ms.unwrap_or_default() == 0 {
                continue;
            }
            let Some(q) = self.quality(profile, name, now) else {
                continue;
            };
            if name == current {
                incumbent = Some(q.score);
            }
            if best.as_ref().is_none_or(|(_, score)| q.score > *score) {
                best = Some((name.clone(), q.score));
            }
        }
        let best = best?;
        if let Some(score) = incumbent
            && score + SWITCH_MARGIN >= best.1
        {
            return Some((current.into(), score));
        }
        Some(best)
    }
}

/// Interpret only what the core actually reported. A local rule with the same
/// type and payload is a hint, not proof of origin after a configuration change.
pub fn explain(conn: &ConnectionItem, settings: &AppSettings) -> String {
    let kind = conn.rule.replace(['-', '_'], "").to_ascii_lowercase();
    let matching_rule = settings
        .app_exclusions
        .iter()
        .filter(|r| r.enabled)
        .map(|r| r.to_mihomo_rule(r.resolved_target(default_route(settings))))
        .chain(
            settings
                .domain_exclusions
                .iter()
                .filter(|r| r.enabled)
                .map(|r| r.to_mihomo_rule(r.resolved_target(default_route(settings)))),
        )
        .find_map(|rule| {
            let (ty, rest) = rule.split_once(',')?;
            let (pattern, target) = rest.rsplit_once(',')?;
            (ty.replace('-', "").eq_ignore_ascii_case(&kind)
                && pattern.eq_ignore_ascii_case(&conn.rule_payload))
            .then(|| target.to_string())
        });
    let reason = match (kind.as_str(), matching_rule) {
        (_, Some(target)) => format!("与当前本地规则匹配，设定出口为 {target}"),
        ("match", _) => "未命中更靠前的规则，使用兜底出口".into(),
        ("geoip", _) => "根据目标 IP 的归属地分流".into(),
        ("geosite", _) => "根据域名所属站点集合分流".into(),
        ("ruleset", _) => "命中外部规则集".into(),
        ("", _) => "内核未报告匹配规则".into(),
        _ => "当前本地列表中没有相同的规则，请查看订阅或代理模式".into(),
    };
    let endpoint = conn.chains.last().map(String::as_str).unwrap_or("未报告");
    format!("{reason}  ·  实际出口 {endpoint}")
}

fn default_route(settings: &AppSettings) -> &'static str {
    match settings.exclusion_mode {
        ExclusionMode::Blacklist => "DIRECT",
        ExclusionMode::Whitelist => "默认代理组",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_restores_unsaved_rules_without_changing_device_settings() {
        let mut settings = AppSettings::default();
        Scene::save("  Office ", &mut settings).unwrap();
        assert!(Scene::save("office", &mut settings).is_err());
        settings.proxy_mode = ProxyMode::Direct;
        settings.mixed_port = 8123;
        settings.domain_exclusions[0].target = "My Group".into();
        settings.active_profile_id = Some("current".into());
        let office = settings.scenes[0].clone();
        office.apply(&mut settings);
        assert_eq!(settings.mixed_port, 8123);
        assert_eq!(settings.active_profile_id.as_deref(), Some("current"));
        assert_eq!(settings.proxy_mode, ProxyMode::Rule);
        assert!(settings.domain_exclusions[0].target.is_empty());
        let undo = settings.scenes.last().unwrap().clone();
        undo.apply(&mut settings);
        assert_eq!(settings.proxy_mode, ProxyMode::Direct);
        assert_eq!(settings.domain_exclusions[0].target, "My Group");
        assert_eq!(settings.scenes.len(), 2);
    }

    #[test]
    fn choice_avoids_flapping_but_excludes_current_timeouts() {
        let mut h = NodeHistory::default();
        let mut round = vec![("A".into(), Some(55)), ("B".into(), Some(49))];
        h.record("p", &round, 0);
        assert_eq!(h.choose("p", &round, "A", 0).unwrap().0, "A");
        round[0].1 = None;
        h.record("p", &round, 1);
        assert_eq!(h.choose("p", &round, "A", 1).unwrap().0, "B");
        round[1].1 = None;
        h.record("p", &round, 2);
        assert!(h.choose("p", &round, "B", 2).is_none());
    }

    #[test]
    fn history_penalizes_outages_and_jitter_and_expires() {
        let mut h = NodeHistory::default();
        for i in 0..20 {
            let round = vec![
                ("stable".into(), Some(90)),
                ("spiky".into(), Some(if i % 2 == 0 { 179 } else { 1 })),
                (
                    "unreliable".into(),
                    if i % 2 == 0 { None } else { Some(20) },
                ),
            ];
            h.record("p", &round, i);
            if i == 19 {
                assert_eq!(h.choose("p", &round, "", i).unwrap().0, "stable");
            }
        }
        let restored: NodeHistory =
            serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        let q = restored.quality("p", "stable", 20).unwrap();
        assert_eq!(q.samples.len(), WINDOW);
        assert_eq!(q.success, 1.0);
        assert!(restored.quality("other", "stable", 20).is_none());
        assert!(restored.quality("p", "stable", 20 + WEEK).is_none());
    }

    #[test]
    fn trace_does_not_confuse_suffix_and_exact_match() {
        let mut settings = AppSettings::default();
        settings.domain_exclusions[0].target = "Office".into();
        let mut c = ConnectionItem {
            rule: "DomainSuffix".into(),
            rule_payload: "local".into(),
            chains: vec!["Office".into(), "Node A".into()],
            ..Default::default()
        };
        assert!(explain(&c, &settings).contains("Office"));
        assert!(explain(&c, &settings).contains("Node A"));
        c.rule = "Domain".into();
        assert!(!explain(&c, &settings).contains("Office"));
        c.chains.clear();
        assert!(explain(&c, &settings).contains("未报告"));
    }
}
