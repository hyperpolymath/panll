// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! The one VeriSimDB bridge.
//!
//! PanLL used to carry two bridges that disagreed: `verisim_live.rs` called
//! `/api/octads` and `/api/vcl` (both 404 against verisim-api) and expected
//! fields the server never sends, while `main.rs` held inline commands with
//! the right paths. This module keeps the right paths, moves them out of the
//! GTK-linked binary so they are tested, and is the only place PanLL talks to
//! VeriSimDB.
//!
//! The wire contract is verisim-api's router (`rust-core/verisim-api/src/
//! lib.rs`, `build_router`), mounted at `/api/v1` (and at the root):
//!
//! | Command | Request |
//! |---|---|
//! | `verisim_health` | `GET /api/v1/health` |
//! | `verisim_octads_list` | `GET /api/v1/octads?limit&offset` |
//! | `verisim_octads_get` | `GET /api/v1/octads/{id}` |
//! | `verisim_vcl_execute` | `POST /api/v1/vcl/execute` `{"query": …}` |
//! | `verisim_drift_entity` | `GET /api/v1/drift/entity/{id}` |
//! | `verisim_normalizer_trigger` | `POST /api/v1/normalizer/trigger/{id}` |
//! | `verisim_save_state`, `verisim_load_state` | `POST`/`GET /api/v1/state/{key}` |
//! | `verisim_orch_status` | `GET {VERISIMDB_ORCH_URL}/status` |
//!
//! `/state/{key}` is not served by verisim-api as of verisimdb `3f3a905`:
//! those two commands return its HTTP 404 as an error and never fall back.
//!
//! Every failure is returned to the caller as an error. Nothing here turns a
//! failed call into empty data.

pub mod commands;
pub mod scans;

use crate::http_client::ServiceEndpoint;

// panic-attack:allow insecure-protocol — localhost dev endpoint
/// Default VeriSimDB server root.
pub const DEFAULT_VERISIMDB_URL: &str = "http://localhost:8080";

// panic-attack:allow insecure-protocol — localhost dev endpoint
/// Default VeriSimDB orchestration (Elixir) root.
pub const DEFAULT_ORCH_URL: &str = "http://localhost:4080";

/// The API version prefix verisim-api mounts its router under.
pub const API_PREFIX: &str = "/api/v1";

/// The server root from a configured URL. Accepts both conventions PanLL
/// has used for `VERISIMDB_URL`: the bare root (`http://host:8080`) and the
/// root with the API prefix (`http://host:8080/api/v1`).
pub fn server_root(configured: &str) -> String {
    let trimmed = configured.trim().trim_end_matches('/');
    trimmed
        .strip_suffix(API_PREFIX)
        .unwrap_or(trimmed)
        .trim_end_matches('/')
        .to_string()
}

/// `VERISIMDB_URL` (or the default), as a server root.
pub fn configured_root() -> String {
    server_root(
        &std::env::var("VERISIMDB_URL").unwrap_or_else(|_| DEFAULT_VERISIMDB_URL.to_string()),
    )
}

/// The API endpoint (`<root>/api/v1`) with the given timeout.
pub fn api_endpoint(timeout_secs: u64) -> ServiceEndpoint {
    ServiceEndpoint::new(&format!("{}{}", configured_root(), API_PREFIX)).with_timeout(timeout_secs)
}

/// The orchestration endpoint (`VERISIMDB_ORCH_URL`).
pub fn orch_endpoint(timeout_secs: u64) -> ServiceEndpoint {
    let url = std::env::var("VERISIMDB_ORCH_URL").unwrap_or_else(|_| DEFAULT_ORCH_URL.to_string());
    ServiceEndpoint::new(&url).with_timeout(timeout_secs)
}

/// Percent-encode one path segment (an id or key), so an id with `/` or
/// `?` in it cannot address a different route.
pub fn segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_both_url_conventions() {
        for raw in [
            "http://localhost:8080",
            "http://localhost:8080/",
            "http://localhost:8080/api/v1",
            "http://localhost:8080/api/v1/",
            " http://localhost:8080/api/v1 ",
        ] {
            assert_eq!(server_root(raw), "http://localhost:8080", "{raw:?}");
        }
        assert_eq!(
            server_root("https://db.example/verisim"),
            "https://db.example/verisim"
        );
    }

    #[test]
    fn encodes_path_segments() {
        assert_eq!(segment("abc-123_x.y~z"), "abc-123_x.y~z");
        assert_eq!(segment("a/b?c d"), "a%2Fb%3Fc%20d");
    }
}
