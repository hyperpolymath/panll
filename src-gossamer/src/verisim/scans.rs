// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! Hypatia scan results, read through the VeriSim bridge.
//!
//! Hypatia's scans are kept in `hyperpolymath/verisimdb-data` as one file
//! per repo, `scans/<repo-name>.json`, each with a `weak_points` array whose
//! items carry a `severity`. Two sources are supported:
//!
//! - **Fixture** (`PANLL_SCANS_FIXTURE=<dir>`): read those files directly,
//!   read-only. This is the stand-in while VeriSimDB cannot yet return
//!   octad content.
//! - **VeriSim** (the default): read the scans as octads through this
//!   bridge. verisim-api's `GET /api/v1/octads/{id}` returns modality flags
//!   only, and the octad schema (one schema, in Idris2) and the scan loader
//!   are being written in hyperpolymath/verisimdb (branches
//!   `claude/lucid-hopper-wvkv5e`, `-readback`, `-scan-loader`). PanLL does
//!   not define its own octad shape, so until those land this source
//!   reports [`ScanError::ReadbackPending`] after checking the server's
//!   health. It never returns an empty list in place of data.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// Weak-point counts by severity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SeverityCounts {
    pub critical: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
    /// Any severity outside the four above (kept, not dropped).
    pub other: u32,
}

impl SeverityCounts {
    pub fn add(&mut self, severity: &str) {
        match severity.to_ascii_lowercase().as_str() {
            "critical" => self.critical += 1,
            "high" => self.high += 1,
            "medium" => self.medium += 1,
            "low" => self.low += 1,
            _ => self.other += 1,
        }
    }

    pub fn total(&self) -> u32 {
        self.critical + self.high + self.medium + self.low + self.other
    }
}

/// One repo's scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoScan {
    /// The repo name the scan is filed under (Hypatia keys scans by name).
    pub repo_name: String,
    pub counts: SeverityCounts,
    /// Hypatia's scan `schema_version`, when given.
    pub schema_version: Option<String>,
    /// Where it was read from (a file path or an octad id).
    pub origin: String,
}

/// A scan source entry that was not a readable per-repo scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub origin: String,
    pub reason: String,
}

/// Where scans come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanSource {
    /// A directory of `<repo>.json` scan files, read directly.
    Fixture(PathBuf),
    /// VeriSimDB, through this bridge.
    VeriSim,
}

impl ScanSource {
    /// `PANLL_SCANS_FIXTURE` selects a fixture directory; otherwise VeriSim.
    pub fn from_env() -> ScanSource {
        match std::env::var("PANLL_SCANS_FIXTURE") {
            Ok(dir) if !dir.trim().is_empty() => ScanSource::Fixture(PathBuf::from(dir)),
            _ => ScanSource::VeriSim,
        }
    }

    /// `"fixture"` or `"verisim"`.
    pub fn kind(&self) -> &'static str {
        match self {
            ScanSource::Fixture(_) => "fixture",
            ScanSource::VeriSim => "verisim",
        }
    }

    /// The directory or the API base URL.
    pub fn location(&self) -> String {
        match self {
            ScanSource::Fixture(dir) => dir.display().to_string(),
            ScanSource::VeriSim => format!("{}{}", super::configured_root(), super::API_PREFIX),
        }
    }
}

/// Why no scans could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScanError {
    /// The fixture directory could not be read.
    Fixture { dir: String, error: String },
    /// VeriSimDB cannot return scan content yet (see the module docs).
    ReadbackPending { health: String },
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScanError::Fixture { dir, error } => {
                write!(f, "cannot read scan fixture {dir}: {error}")
            }
            ScanError::ReadbackPending { health } => write!(
                f,
                "VeriSimDB cannot return scan content yet: GET /api/v1/octads/{{id}} has no \
                 modality content and the scan loader is not merged (verisimdb \
                 claude/lucid-hopper-wvkv5e-readback, -scan-loader). Server health: {health}. \
                 Set PANLL_SCANS_FIXTURE to a verisimdb-data scans/ directory to read the files."
            ),
        }
    }
}

/// Read every scan from `source`.
pub async fn load(source: &ScanSource) -> Result<(Vec<RepoScan>, Vec<Skipped>), ScanError> {
    match source {
        ScanSource::Fixture(dir) => load_dir(dir),
        ScanSource::VeriSim => {
            let health = match super::commands::verisim_health().await {
                Ok(body) => format!("reachable ({})", body.trim()),
                Err(e) => format!("unreachable ({e})"),
            };
            Err(ScanError::ReadbackPending { health })
        }
    }
}

/// Read a directory of Hypatia scan files.
pub fn load_dir(dir: &Path) -> Result<(Vec<RepoScan>, Vec<Skipped>), ScanError> {
    let fail = |e: std::io::Error| ScanError::Fixture {
        dir: dir.display().to_string(),
        error: e.to_string(),
    };
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(fail)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    let mut scans = Vec::new();
    let mut skipped = Vec::new();
    for path in paths {
        let origin = path.display().to_string();
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| parse_scan(&name, &text, &origin))
        {
            Ok(scan) => scans.push(scan),
            Err(reason) => skipped.push(Skipped { origin, reason }),
        }
    }
    Ok((scans, skipped))
}

/// Parse one scan document filed under `repo_name`.
pub fn parse_scan(repo_name: &str, text: &str, origin: &str) -> Result<RepoScan, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let points = value
        .get("weak_points")
        .and_then(|v| v.as_array())
        .ok_or("not a per-repo scan: no weak_points array")?;
    let mut counts = SeverityCounts::default();
    for p in points {
        counts.add(p.get("severity").and_then(|s| s.as_str()).unwrap_or(""));
    }
    Ok(RepoScan {
        repo_name: repo_name.to_string(),
        counts,
        schema_version: value
            .get("schema_version")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        origin: origin.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_severity_and_keeps_unknown_ones() {
        let text = r#"{"schema_version":"2.6","weak_points":[
            {"severity":"Critical"},{"severity":"High"},{"severity":"High"},
            {"severity":"Medium"},{"severity":"Low"},{"severity":"Info"},{}]}"#;
        let s = parse_scan("panll", text, "x").unwrap();
        assert_eq!(
            s.counts,
            SeverityCounts {
                critical: 1,
                high: 2,
                medium: 1,
                low: 1,
                other: 2
            }
        );
        assert_eq!(s.counts.total(), 7);
        assert_eq!(s.schema_version.as_deref(), Some("2.6"));
    }

    #[test]
    fn a_non_scan_document_is_skipped_with_a_reason() {
        let err = parse_scan("assemblyline-x", r#"{"repos_scanned":152}"#, "x").unwrap_err();
        assert!(err.contains("weak_points"), "{err}");
        assert!(parse_scan("x", "not json", "x")
            .unwrap_err()
            .contains("not JSON"));
    }

    #[test]
    fn reads_the_committed_fixture() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scans");
        let (scans, skipped) = load_dir(&dir).unwrap();
        let names: Vec<&str> = scans.iter().map(|s| s.repo_name.as_str()).collect();
        assert_eq!(names, ["not-in-registry", "panll", "standards"]);
        assert_eq!(skipped.len(), 1, "{skipped:?}");
        let panll = scans.iter().find(|s| s.repo_name == "panll").unwrap();
        assert_eq!(panll.counts.critical, 1);
        assert_eq!(panll.counts.total(), 4);
    }

    #[test]
    fn a_missing_fixture_dir_is_an_error() {
        let err = load_dir(Path::new("/no/such/scans")).unwrap_err();
        assert!(matches!(err, ScanError::Fixture { .. }));
    }

    #[test]
    fn the_verisim_source_reports_pending_readback_not_empty_data() {
        let _env = crate::test_env::lock();
        std::env::set_var("VERISIMDB_URL", "http://127.0.0.1:9");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt.block_on(load(&ScanSource::VeriSim)).unwrap_err();
        std::env::remove_var("VERISIMDB_URL");
        assert!(
            matches!(&err, ScanError::ReadbackPending { health } if health.starts_with("unreachable"))
        );
        assert!(err.to_string().contains("PANLL_SCANS_FIXTURE"));
    }

    #[test]
    fn the_source_is_chosen_by_env() {
        let _env = crate::test_env::lock();
        std::env::remove_var("PANLL_SCANS_FIXTURE");
        assert_eq!(ScanSource::from_env(), ScanSource::VeriSim);
        std::env::set_var("PANLL_SCANS_FIXTURE", "/d");
        assert_eq!(
            ScanSource::from_env(),
            ScanSource::Fixture(PathBuf::from("/d"))
        );
        std::env::remove_var("PANLL_SCANS_FIXTURE");
    }
}
