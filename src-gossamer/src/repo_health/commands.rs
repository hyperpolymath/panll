// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! Repo health IPC command.

use crate::chora::registry;
use crate::verisim::scans::ScanSource;
use std::path::PathBuf;

/// PanLL's own checkout: `PANLL_REPO_DIR`, else this source tree.
fn repo_dir() -> PathBuf {
    std::env::var("PANLL_REPO_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

/// The repo-health report as JSON: rows keyed by chora id, with the scan
/// source, the registry used, PanLL's own identity, skipped files and
/// totals. Scans come from `PANLL_SCANS_FIXTURE` or VeriSimDB; the
/// registry from `PANLL_CHORA_REGISTRY`.
pub async fn repo_health_list() -> Result<String, String> {
    let report = super::report(
        &ScanSource::from_env(),
        &registry::default_location(),
        &repo_dir(),
    )
    .await
    .map_err(|e| e.to_string())?;
    serde_json::to_string(&report).map_err(|e| format!("JSON serialise error: {e}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_command_returns_the_fixture_report_through_the_ipc_table() {
        let _env = crate::test_env::lock();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        std::env::set_var("PANLL_SCANS_FIXTURE", fixtures.join("scans"));
        std::env::set_var(
            "PANLL_CHORA_REGISTRY",
            fixtures.join("chora-registry_praxis.deed"),
        );
        std::env::set_var("PANLL_REPO_DIR", &fixtures);
        let cmd = crate::ipc::commands()
            .into_iter()
            .find(|c| c.name == "repo_health_list")
            .unwrap();
        let response = (cmd.handler)(serde_json::json!({})).unwrap();
        for k in [
            "PANLL_SCANS_FIXTURE",
            "PANLL_CHORA_REGISTRY",
            "PANLL_REPO_DIR",
        ] {
            std::env::remove_var(k);
        }
        assert_eq!(response["ok"], true, "{response}");
        let rows = response["result"]["rows"].as_array().unwrap();
        assert_eq!(rows[0]["name"], "panll");
        assert_eq!(rows[0]["is_self"], true);
        assert_eq!(rows[0]["uuid"], "7c88fa4f-896d-8d24-8389-196be4697013");
        assert_eq!(response["result"]["source"]["kind"], "fixture");
    }

    /// The fixture report, as the panel receives it, is committed as
    /// `tests/fixtures/repo-health-envelope.json` (with this checkout's path
    /// replaced by `<checkout>`), so the AffineScript panel's tests decode
    /// exactly what the backend sends. `PANLL_BLESS=1` rewrites it.
    #[test]
    fn the_committed_envelope_matches_the_backend() {
        let _env = crate::test_env::lock();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let fixtures = root.join("tests/fixtures");
        std::env::set_var("PANLL_SCANS_FIXTURE", fixtures.join("scans"));
        std::env::set_var(
            "PANLL_CHORA_REGISTRY",
            fixtures.join("chora-registry_praxis.deed"),
        );
        std::env::set_var("PANLL_REPO_DIR", &fixtures);
        let cmd = crate::ipc::commands()
            .into_iter()
            .find(|c| c.name == "repo_health_list")
            .unwrap();
        let response = (cmd.handler)(serde_json::json!({})).unwrap();
        for k in [
            "PANLL_SCANS_FIXTURE",
            "PANLL_CHORA_REGISTRY",
            "PANLL_REPO_DIR",
        ] {
            std::env::remove_var(k);
        }
        let text = serde_json::to_string(&response)
            .unwrap()
            .replace(&root.display().to_string(), "<checkout>")
            + "\n";
        let golden = fixtures.join("repo-health-envelope.json");
        if std::env::var_os("PANLL_BLESS").is_some() {
            std::fs::write(&golden, &text).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&golden).unwrap(),
            text,
            "run with PANLL_BLESS=1 to update"
        );
    }

    #[test]
    fn without_a_fixture_the_verisim_source_fails_loudly() {
        let _env = crate::test_env::lock();
        std::env::remove_var("PANLL_SCANS_FIXTURE");
        std::env::set_var("VERISIMDB_URL", "http://127.0.0.1:9");
        let cmd = crate::ipc::commands()
            .into_iter()
            .find(|c| c.name == "repo_health_list")
            .unwrap();
        let response = (cmd.handler)(serde_json::json!({})).unwrap();
        std::env::remove_var("VERISIMDB_URL");
        assert_eq!(response["ok"], false);
        assert!(response["error"]
            .as_str()
            .unwrap()
            .contains("cannot return scan content yet"));
    }
}
