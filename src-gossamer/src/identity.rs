// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! Identity — Named identity snapshots for PanLL Connected Workbench.
//!
//! Captures the full user configuration (panel state, settings, service URLs)
//! as a named snapshot that can be restored or broadcast to team members.
//!
//! Storage is one explicit store, chosen by `PANLL_IDENTITY_STORE`:
//!
//! - `local` (the default): JSON files in `~/.panll/identities/`. This is an
//!   offline store by choice, not a fallback, and every response says so
//!   with `"store": "local"` and the file's `"location"`.
//! - `verisim`: VeriSimDB's `/api/v1/state/{id}`, through the one VeriSim
//!   bridge's endpoint ([`crate::verisim`]). A failed call is an error; it
//!   never falls back to disk. verisim-api does not serve `/state` as of
//!   verisimdb `3f3a905`, so this store fails loudly until it does, and it
//!   has no list or delete route.
//!
//! Any other value is an error rather than a silent default. (Before this,
//! a save tried VeriSimDB, got a 404, and wrote to disk without saying so,
//! while list and delete only ever read the disk.)
//!
//! Part of Connected Workbench v0.2.0.

use crate::http_client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// A named identity snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentitySnapshot {
    /// Unique snapshot identifier (UUID v4).
    pub id: String,
    /// Human-readable snapshot name.
    pub name: String,
    /// ISO 8601 creation timestamp.
    pub created_at: String,
    /// Panel state JSON (from Storage.serialize()).
    pub panll_state: String,
    /// Settings JSON (from settings_get()).
    pub settings: String,
    /// Service registry JSON (from service_registry_get()).
    pub service_urls: String,
}

/// Compact snapshot metadata (for listing without full payloads).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotMeta {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

/// Where identity snapshots are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityStore {
    /// JSON files in this directory (default `~/.panll/identities/`).
    Local(PathBuf),
    /// VeriSimDB `/api/v1/state/{id}`.
    VeriSim,
}

impl IdentityStore {
    /// The store `PANLL_IDENTITY_STORE` selects: `local` (default) or
    /// `verisim`. Any other value is an error.
    pub fn from_env() -> Result<IdentityStore, String> {
        match std::env::var("PANLL_IDENTITY_STORE")
            .ok()
            .as_deref()
            .map(str::trim)
        {
            None | Some("") | Some("local") => Ok(IdentityStore::Local(identities_dir())),
            Some("verisim") => Ok(IdentityStore::VeriSim),
            Some(other) => Err(format!(
                "PANLL_IDENTITY_STORE={other:?} is not a store; use \"local\" or \"verisim\""
            )),
        }
    }

    /// `"local"` or `"verisim"`, as reported in every response.
    pub fn name(&self) -> &'static str {
        match self {
            IdentityStore::Local(_) => "local",
            IdentityStore::VeriSim => "verisim",
        }
    }

    /// Save a new snapshot and return it, with `store` and `location`.
    pub fn save(
        &self,
        name: &str,
        panll_state: &str,
        settings: &str,
        service_urls: &str,
    ) -> Result<serde_json::Value, String> {
        let snapshot = IdentitySnapshot {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            created_at: iso_now(),
            panll_state: panll_state.to_string(),
            settings: settings.to_string(),
            service_urls: service_urls.to_string(),
        };
        let json_str = serde_json::to_string_pretty(&snapshot)
            .map_err(|e| format!("JSON serialise error: {}", e))?;
        let location = match self {
            IdentityStore::Local(dir) => {
                fs::create_dir_all(dir)
                    .map_err(|e| format!("Failed to create identities dir: {}", e))?;
                let path = dir.join(format!("{}.json", snapshot.id));
                fs::write(&path, &json_str)
                    .map_err(|e| format!("Failed to write snapshot: {}", e))?;
                path.display().to_string()
            }
            IdentityStore::VeriSim => {
                let endpoint = crate::verisim::api_endpoint(10);
                let path = state_path(&snapshot.id);
                http_client::blocking::post_raw(&endpoint, &path, &json!({"state": json_str}))
                    .map_err(|e| format!("identity store verisim: save failed: {e}"))?;
                format!("{}{}", endpoint.base_url, path)
            }
        };
        let mut value =
            serde_json::to_value(&snapshot).map_err(|e| format!("JSON serialise error: {}", e))?;
        value["store"] = json!(self.name());
        value["location"] = json!(location);
        Ok(value)
    }

    /// Load a snapshot by id, with `store` added.
    pub fn load(&self, id: &str) -> Result<serde_json::Value, String> {
        let mut value = match self {
            IdentityStore::Local(dir) => {
                let path = dir.join(format!("{}.json", safe_id(id)?));
                let contents =
                    fs::read_to_string(&path).map_err(|e| format!("Snapshot not found: {}", e))?;
                serde_json::from_str::<serde_json::Value>(&contents)
                    .map_err(|e| format!("JSON parse error: {}", e))?
            }
            IdentityStore::VeriSim => {
                let endpoint = crate::verisim::api_endpoint(10);
                let body = http_client::blocking::get_raw(&endpoint, &state_path(id))
                    .map_err(|e| format!("identity store verisim: load failed: {e}"))?;
                serde_json::from_str::<serde_json::Value>(&body)
                    .map_err(|e| format!("identity store verisim: unreadable reply: {e}"))?
            }
        };
        if let Some(obj) = value.as_object_mut() {
            obj.insert("store".into(), json!(self.name()));
        }
        Ok(value)
    }

    /// List snapshot metadata, newest first.
    pub fn list(&self) -> Result<serde_json::Value, String> {
        let IdentityStore::Local(dir) = self else {
            return Err(NO_VERISIM_ROUTE.replace("{op}", "list"));
        };
        let mut metas: Vec<SnapshotMeta> = Vec::new();
        if dir.exists() {
            let entries =
                fs::read_dir(dir).map_err(|e| format!("Failed to read identities dir: {}", e))?;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map(|e| e == "json").unwrap_or(false) {
                    if let Ok(contents) = fs::read_to_string(&path) {
                        if let Ok(snapshot) = serde_json::from_str::<IdentitySnapshot>(&contents) {
                            metas.push(SnapshotMeta {
                                id: snapshot.id,
                                name: snapshot.name,
                                created_at: snapshot.created_at,
                            });
                        }
                    }
                }
            }
        }
        // Sort by creation time (newest first)
        metas.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(
            json!({ "store": self.name(), "location": dir.display().to_string(), "snapshots": metas }),
        )
    }

    /// Delete a snapshot by id.
    pub fn delete(&self, id: &str) -> Result<serde_json::Value, String> {
        let IdentityStore::Local(dir) = self else {
            return Err(NO_VERISIM_ROUTE.replace("{op}", "delete"));
        };
        let path = dir.join(format!("{}.json", safe_id(id)?));
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("Failed to delete snapshot: {}", e))?;
            Ok(json!({"deleted": id, "store": self.name()}))
        } else {
            Err(format!("Snapshot not found: {}", id))
        }
    }
}

const NO_VERISIM_ROUTE: &str = "identity store verisim: {op} is not available: \
     verisim-api has no route to {op} state; use PANLL_IDENTITY_STORE=local";

/// `/state/{id}`, with the id encoded as one path segment.
fn state_path(id: &str) -> String {
    format!("/state/{}", crate::verisim::segment(id))
}

/// A snapshot id used as a file name must not leave the directory.
fn safe_id(id: &str) -> Result<&str, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("invalid snapshot id {id:?}"));
    }
    Ok(id)
}

/// Directory for identity snapshot storage: `~/.panll/identities/`.
fn identities_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".panll")
        .join("identities")
}

/// Seconds since the Unix epoch, with a `Z` suffix (sorts and displays).
fn iso_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{}Z", secs)
}

/// Save a new identity snapshot in the store `PANLL_IDENTITY_STORE` selects.
pub fn identity_save(
    name: &str,
    panll_state: &str,
    settings: &str,
    service_urls: &str,
) -> Result<serde_json::Value, String> {
    IdentityStore::from_env()?.save(name, panll_state, settings, service_urls)
}

/// Load an identity snapshot by ID from the selected store.
pub fn identity_load(id: &str) -> Result<serde_json::Value, String> {
    IdentityStore::from_env()?.load(id)
}

/// List identity snapshots (metadata only) in the selected store.
pub fn identity_list() -> Result<serde_json::Value, String> {
    IdentityStore::from_env()?.list()
}

/// Delete an identity snapshot by ID from the selected store.
pub fn identity_delete(id: &str) -> Result<serde_json::Value, String> {
    IdentityStore::from_env()?.delete(id)
}

// =========================================================================
// Team Replication (Phase 5)
// =========================================================================

/// Broadcast an identity snapshot to team members via Burble.
///
/// POST to the Burble server's broadcast endpoint. Team members receive
/// the snapshot and can choose to apply it.
pub fn team_broadcast_state(snapshot_json: &str) -> Result<serde_json::Value, String> {
    let burble_url = std::env::var("BURBLE_URL").unwrap_or_else(|_| "http://localhost:6473".into());
    let endpoint = http_client::ServiceEndpoint::new(&burble_url);
    let body = json!({
        "type": "identity_snapshot",
        "payload": snapshot_json
    });
    let response = http_client::blocking::post_raw(&endpoint, "/api/v1/broadcast", &body)?;
    Ok(serde_json::from_str::<serde_json::Value>(&response)
        .unwrap_or_else(|_| json!({"response": response})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_http::Server;

    fn temp_store(tag: &str) -> (IdentityStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("panll-identity-{tag}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        (IdentityStore::Local(dir.clone()), dir)
    }

    #[test]
    fn local_store_round_trips_and_says_where() {
        let (store, dir) = temp_store("local");
        let saved = store.save("n", "{}", "{}", "{}").unwrap();
        assert_eq!(saved["store"], "local");
        let id = saved["id"].as_str().unwrap().to_string();
        assert!(saved["location"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{id}.json")));
        assert_eq!(store.load(&id).unwrap()["name"], "n");
        let listed = store.list().unwrap();
        assert_eq!(listed["store"], "local");
        assert_eq!(listed["snapshots"][0]["id"], id.as_str());
        assert_eq!(store.delete(&id).unwrap()["deleted"], id.as_str());
        assert!(store.load(&id).is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn local_store_refuses_path_ids() {
        let (store, _) = temp_store("ids");
        assert!(store
            .load("../../etc/passwd")
            .unwrap_err()
            .contains("invalid snapshot id"));
        assert!(store
            .delete("a/b")
            .unwrap_err()
            .contains("invalid snapshot id"));
    }

    #[test]
    fn verisim_store_fails_loudly_and_writes_nothing_to_disk() {
        let _env = crate::test_env::lock();
        let server = Server::start(vec![(404, "".into()), (404, "".into())]).expect("test server");
        std::env::set_var("VERISIMDB_URL", &server.base);
        let save = IdentityStore::VeriSim.save("n", "{}", "{}", "{}");
        let load = IdentityStore::VeriSim.load("abc");
        std::env::remove_var("VERISIMDB_URL");
        let reqs = server.finish();
        let err = save.unwrap_err();
        assert!(err.contains("verisim") && err.contains("404"), "{err}");
        assert!(load.unwrap_err().contains("404"));
        assert_eq!(reqs[0].method, "POST");
        assert!(
            reqs[0].path.starts_with("/api/v1/state/"),
            "{}",
            reqs[0].path
        );
        assert_eq!(reqs[1].path, "/api/v1/state/abc");
        assert!(IdentityStore::VeriSim
            .list()
            .unwrap_err()
            .contains("PANLL_IDENTITY_STORE=local"));
        assert!(IdentityStore::VeriSim.delete("abc").is_err());
    }

    #[test]
    fn the_store_is_chosen_explicitly() {
        let _env = crate::test_env::lock();
        std::env::remove_var("PANLL_IDENTITY_STORE");
        assert_eq!(IdentityStore::from_env().unwrap().name(), "local");
        std::env::set_var("PANLL_IDENTITY_STORE", "verisim");
        assert_eq!(IdentityStore::from_env().unwrap(), IdentityStore::VeriSim);
        std::env::set_var("PANLL_IDENTITY_STORE", "disk");
        let err = IdentityStore::from_env().unwrap_err();
        std::env::remove_var("PANLL_IDENTITY_STORE");
        assert!(err.contains("not a store"), "{err}");
    }
}
