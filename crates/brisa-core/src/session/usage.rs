//! Telemetría local particionada mensualmente `usage-YYYY-MM.jsonl` (`OPT-016`, `RF-003`).

use super::SessionError;
use crate::platform::{ensure_private_dir, ensure_private_file};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub schema_version: u32,
    pub ts_unix_ms: u64,
    pub repo_hash: String,
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub ttft_ms: u64,
    pub tool_ms: u64,
    pub turn_ms: u64,
    pub interventions: u32,
    pub active_skills: Vec<String>,
    pub estimated_cost_usd: f64,
}

pub struct UsageLog;

impl UsageLog {
    pub fn file_for_timestamp(brisa_data_dir: &Path, ts_unix_ms: u64) -> PathBuf {
        let (year, month) = year_month_from_unix_ms(ts_unix_ms);
        brisa_data_dir
            .join("usage")
            .join(format!("usage-{year:04}-{month:02}.jsonl"))
    }

    /// Registra telemetría operativa mensual (`0600`/DACL NTFS), sin prompts ni secretos.
    pub fn append(brisa_data_dir: &Path, record: &UsageRecord) -> Result<PathBuf, SessionError> {
        let usage_dir = brisa_data_dir.join("usage");
        ensure_private_dir(&usage_dir)?;
        let path = Self::file_for_timestamp(brisa_data_dir, record.ts_unix_ms);
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');

        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path)?;
        file.write_all(&line)?;
        file.sync_all()?;
        ensure_private_file(&path)?;
        Ok(path)
    }

    /// Elimina archivos `usage-YYYY-MM.jsonl` más antiguos que `retention_months`.
    pub fn prune_older_than_months(
        brisa_data_dir: &Path,
        now_unix_ms: u64,
        retention_months: u32,
    ) -> Result<usize, SessionError> {
        let usage_dir = brisa_data_dir.join("usage");
        if !usage_dir.exists() {
            return Ok(0);
        }
        let (cur_y, cur_m) = year_month_from_unix_ms(now_unix_ms);
        let cur_total = cur_y * 12 + (cur_m as i32 - 1);
        let mut deleted = 0usize;

        for entry in fs::read_dir(&usage_dir)? {
            let entry = entry?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some((y, m)) = parse_usage_filename(name) {
                let file_total = y * 12 + (m as i32 - 1);
                if cur_total - file_total > retention_months as i32
                    && fs::remove_file(&path).is_ok()
                {
                    deleted += 1;
                }
            }
        }
        Ok(deleted)
    }
}

/// Conversión calendario civil UTC sin dependencias externas (algoritmo de Hinnant).
pub fn year_month_from_unix_ms(ts_unix_ms: u64) -> (i32, u32) {
    let days = (ts_unix_ms / 86_400_000) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u32)
}

fn parse_usage_filename(name: &str) -> Option<(i32, u32)> {
    let stem = name.strip_prefix("usage-")?.strip_suffix(".jsonl")?;
    let (y_str, m_str) = stem.split_once('-')?;
    let y: i32 = y_str.parse().ok()?;
    let m: u32 = m_str.parse().ok()?;
    if (1..=12).contains(&m) {
        Some((y, m))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_utc_year_month_correctly() {
        // 2026-12-30T00:00:00Z -> ~1798588800000 ms
        assert_eq!(year_month_from_unix_ms(1_798_588_800_000), (2026, 12));
        assert_eq!(year_month_from_unix_ms(0), (1970, 1));
    }
}
