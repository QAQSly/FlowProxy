//! 本地流量历史；原始连接、域名、文件路径和订阅信息不落盘。
mod merge;
mod webdav;

pub(crate) use merge::merge_profiles;
pub(crate) use webdav::WebDav;

use crate::config::app_data_dir;
use crate::model::ConnectionsSnapshot;
use chrono::{Datelike, Duration, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::Instant;

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Day {
    pub upload: u64,
    pub download: u64,
    pub apps: HashMap<String, u64>,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct History {
    pub days: BTreeMap<String, Day>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub budget_gib: u32,
    #[serde(default)]
    last_warning: Option<(i32, u32, u8)>,
    #[serde(skip)]
    last_totals: Option<(u64, u64)>,
    #[serde(skip)]
    connections: HashMap<String, u64>,
    #[serde(skip)]
    last_save: Option<Instant>,
    #[serde(skip)]
    pub save_error: bool,
}

impl History {
    pub fn load() -> Self {
        let path = app_data_dir().join("traffic.json");
        let mut history = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| Self {
                paused: true,
                save_error: true,
                ..Self::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => Self {
                paused: true,
                save_error: true,
                ..Self::default()
            },
        };
        history.prune(Local::now().date_naive());
        history
    }

    fn prune(&mut self, today: NaiveDate) {
        let earliest = today - Duration::days(30);
        self.days.retain(|key, _| {
            key.parse::<NaiveDate>()
                .is_ok_and(|d| d >= earliest && d <= today)
        });
    }

    fn write(&self, dir: &Path) -> anyhow::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.persist(dir.join("traffic.json"))?;
        Ok(())
    }

    pub fn save(&mut self) {
        if self.save_error && self.paused && self.last_save.is_none() {
            // Don't replace an unreadable file on normal application exit.
            return;
        }
        self.save_error = self.write(&app_data_dir()).is_err();
        self.last_save = Some(Instant::now());
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.last_totals = None;
        self.connections.clear();
        self.save();
    }

    pub fn record(&mut self, conns: &ConnectionsSnapshot) -> Option<&'static str> {
        if self.paused {
            return None;
        }
        let today = Local::now().date_naive();
        self.sample(conns, today);
        let warning = self.check_budget(today);
        if warning.is_some() || self.last_save.is_none_or(|t| t.elapsed().as_secs() >= 60) {
            self.save();
        }
        warning
    }

    pub fn set_budget(&mut self, gib: u32) {
        self.budget_gib = gib;
        self.last_warning = None;
        self.save();
    }

    pub fn monthly_bytes(&self, today: NaiveDate) -> u64 {
        let start = today.with_day(1).unwrap().to_string();
        self.days
            .range(start..=today.to_string())
            .fold(0u64, |sum, (_, day)| {
                sum.saturating_add(day.upload).saturating_add(day.download)
            })
    }

    fn check_budget(&mut self, today: NaiveDate) -> Option<&'static str> {
        if self.budget_gib == 0 {
            return None;
        }
        let limit = u64::from(self.budget_gib) << 30;
        let used = self.monthly_bytes(today);
        let (threshold, msg) = if used >= limit {
            (100, "本月本机累计流量已达到预算，请查看数据页")
        } else if used >= limit / 5 * 4 {
            (80, "本月本机累计流量已达预算的 80%")
        } else {
            return None;
        };
        let warning = (today.year(), today.month(), threshold);
        if self.last_warning == Some(warning) {
            return None;
        }
        self.last_warning = Some(warning);
        Some(msg)
    }

    fn sample(&mut self, conns: &ConnectionsSnapshot, date: NaiveDate) {
        // 启动或恢复统计后的第一帧只建立基线，避免将之前的累计量算入今天。
        let totals = (conns.upload_total, conns.download_total);
        let previous = self.last_totals.replace(totals);
        let key = date.to_string();
        if !self.days.contains_key(&key) {
            self.prune(date);
        }
        let day = self.days.entry(key).or_default();
        let mut reset = false;
        if let Some((up, down)) = previous {
            reset = totals.0 < up || totals.1 < down;
            day.upload = day
                .upload
                .saturating_add(if reset { totals.0 } else { totals.0 - up });
            day.download =
                day.download
                    .saturating_add(if reset { totals.1 } else { totals.1 - down });
        }
        // 只持有上一轮仍在运行的连接，按连接 ID 计算增量；短连接可能漏采。
        let mut next = HashMap::with_capacity(conns.connections.len());
        for conn in &conns.connections {
            if conn.id.is_empty() {
                continue;
            }
            let bytes = conn.upload.saturating_add(conn.download);
            if next.insert(conn.id.clone(), bytes).is_some() || previous.is_none() {
                continue;
            }
            let old = if reset {
                0
            } else {
                self.connections.get(&conn.id).copied().unwrap_or(0)
            };
            let delta = bytes.saturating_sub(old);
            if delta > 0 {
                let app = conn
                    .process
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("未知应用");
                let total = day.apps.entry(app.to_owned()).or_default();
                *total = total.saturating_add(delta);
            }
        }
        self.connections = next;
    }

    pub fn summary(&self, end: NaiveDate, span: i64) -> Day {
        let start = end - Duration::days(span.saturating_sub(1));
        let mut result = Day::default();
        for (_, day) in self.days.range(start.to_string()..=end.to_string()) {
            result.upload = result.upload.saturating_add(day.upload);
            result.download = result.download.saturating_add(day.download);
            for (name, bytes) in &day.apps {
                let n = result.apps.entry(name.clone()).or_default();
                *n = n.saturating_add(*bytes);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ConnectionItem;

    fn snapshot(total: u64, id: &str) -> ConnectionsSnapshot {
        ConnectionsSnapshot {
            download_total: total,
            connections: vec![ConnectionItem {
                id: id.into(),
                process: r"C:\Users\test\browser.exe".into(),
                host: "private.example".into(),
                download: total,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn tracks_deltas_and_resets_across_days() {
        let mut h = History::default();
        let day = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        h.sample(&snapshot(40, "first"), day);
        h.sample(&snapshot(100, "first"), day);
        h.sample(&snapshot(105, "first"), day + Duration::days(1));
        h.sample(&snapshot(10, "second"), day + Duration::days(1));
        let today = h.summary(day + Duration::days(1), 1);
        assert_eq!(today.download, 15);
        assert_eq!(today.apps["browser.exe"], 15);
        assert_eq!(h.summary(day + Duration::days(1), 7).download, 75);
        let data = serde_json::to_string(&h).unwrap();
        assert!(!data.contains("private") && !data.contains("Users") && !data.contains("first"));
        h.sample(&snapshot(11, "second"), day + Duration::days(31));
        assert!(!h.days.contains_key(&day.to_string()));
    }

    #[test]
    fn warns_once_per_threshold_and_resets_each_month() {
        let mut history = History {
            budget_gib: 10,
            ..Default::default()
        };
        let end = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        history.days.entry("2026-12-01".into()).or_default().upload = 8 << 30;
        history.prune(end);
        assert!(history.check_budget(end).unwrap().contains("80%"));
        assert!(history.check_budget(end).is_none());
        history.days.entry(end.to_string()).or_default().download = 2 << 30;
        assert!(history.check_budget(end).is_some());
        assert!(history.check_budget(end).is_none());
        assert!(history.check_budget(end + Duration::days(1)).is_none());
    }
}
