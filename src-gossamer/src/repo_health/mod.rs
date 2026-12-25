// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! Repo health: Hypatia's weak-point counts per repo, keyed by chora id.
//!
//! PanLL's first real screen (owner decision 2026-12-24). Each row is one
//! repo's scan, read through the VeriSim bridge ([`crate::verisim::scans`]),
//! keyed by its chora `:repo-uuid` from the chora-registry
//! ([`crate::chora::registry`]), with the repo name as a label only. A repo
//! whose name the registry does not resolve to exactly one id is shown as
//! unmapped (or ambiguous), never given a guessed id.
//!
//! PanLL's own row is marked `is_self`. Its id comes from its own
//! `panll_chora.deed` when it has one, else from the registry entry for
//! `panll`.

pub mod commands;

use crate::chora::{self, registry::Registry, registry::Resolution, ChoraId};
use crate::verisim::scans::{self, RepoScan, ScanSource, SeverityCounts, Skipped};
use serde::Serialize;
use std::path::Path;

/// PanLL's own repo name, as Hypatia files its scan.
pub const SELF_NAME: &str = "panll";

/// One row of the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The chora id: the row's key. `None` when unmapped or ambiguous.
    pub uuid: Option<ChoraId>,
    /// The name the scan is filed under: a label.
    pub name: String,
    /// The registry's current name, when the scan used a former one.
    pub registered_name: Option<String>,
    pub owner: Option<String>,
    /// `mapped`, `former_name`, `ambiguous` or `unmapped`.
    pub mapping: &'static str,
    pub is_self: bool,
    pub counts: SeverityCounts,
    pub total: u32,
}

/// Where PanLL's own id came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelfIdentity {
    pub uuid: Option<ChoraId>,
    /// `deed`, `registry`, or `none`.
    pub source: &'static str,
    /// Why the deed was not used, when it was not.
    pub note: Option<String>,
}

/// The whole screen's data.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub source: SourceInfo,
    pub registry: RegistryInfo,
    pub self_identity: SelfIdentity,
    /// Self first, then by critical, high, medium, low, then name.
    pub rows: Vec<Row>,
    pub skipped: Vec<Skipped>,
    pub totals: Totals,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceInfo {
    pub kind: &'static str,
    pub location: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegistryInfo {
    pub location: Option<String>,
    pub entries: usize,
    pub rejected: usize,
    /// Set when the registry could not be loaded; every row is then unmapped.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Totals {
    pub repos: usize,
    pub mapped: usize,
    pub unmapped: usize,
    pub ambiguous: usize,
    pub counts: SeverityCounts,
}

/// PanLL's own chora id: its deed if it has one, else the registry.
pub fn self_identity(repo_dir: &Path, registry: Option<&Registry>) -> SelfIdentity {
    let deed_note = match chora::read_repo_dir(repo_dir) {
        Some(Ok(id)) => {
            return SelfIdentity {
                uuid: Some(id.uuid),
                source: "deed",
                note: None,
            }
        }
        Some(Err(e)) => format!("panll's chora deed is unreadable: {e}"),
        None => format!("no *_chora.deed in {}", repo_dir.display()),
    };
    let uuid = registry.and_then(|r| r.resolve(SELF_NAME).uuid().cloned());
    SelfIdentity {
        source: if uuid.is_some() { "registry" } else { "none" },
        uuid,
        note: Some(deed_note),
    }
}

/// Join scans with the registry into rows.
pub fn build_rows(
    scans: &[RepoScan],
    registry: Option<&Registry>,
    self_id: &SelfIdentity,
) -> Vec<Row> {
    let mut rows: Vec<Row> = scans
        .iter()
        .map(|scan| {
            let resolution = registry
                .map(|r| r.resolve(&scan.repo_name))
                .unwrap_or(Resolution::Unmapped);
            let (uuid, registered_name, owner, mapping) = match &resolution {
                Resolution::Mapped { entry } => (
                    Some(entry.uuid.clone()),
                    None,
                    Some(entry.owner.clone()),
                    "mapped",
                ),
                Resolution::FormerName { entry } => (
                    Some(entry.uuid.clone()),
                    Some(entry.name.clone()),
                    Some(entry.owner.clone()),
                    "former_name",
                ),
                Resolution::Ambiguous { .. } => (None, None, None, "ambiguous"),
                Resolution::Unmapped => (None, None, None, "unmapped"),
            };
            let is_self = match (&uuid, &self_id.uuid) {
                (Some(a), Some(b)) => a == b,
                // Without an id, the name is all there is to go on.
                _ => scan.repo_name == SELF_NAME,
            };
            Row {
                uuid,
                name: scan.repo_name.clone(),
                registered_name,
                owner,
                mapping,
                is_self,
                total: scan.counts.total(),
                counts: scan.counts.clone(),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.is_self
            .cmp(&a.is_self)
            .then(b.counts.critical.cmp(&a.counts.critical))
            .then(b.counts.high.cmp(&a.counts.high))
            .then(b.counts.medium.cmp(&a.counts.medium))
            .then(b.counts.low.cmp(&a.counts.low))
            .then(a.name.cmp(&b.name))
    });
    rows
}

/// Build the report from a scan source, a registry location and PanLL's
/// own checkout. Scan failures are errors; a missing registry is reported
/// in the report and leaves every row unmapped.
pub async fn report(
    source: &ScanSource,
    registry_path: &Path,
    repo_dir: &Path,
) -> Result<Report, scans::ScanError> {
    let (scans, skipped) = scans::load(source).await?;
    let (registry, registry_info) = match Registry::load(registry_path) {
        Ok(r) => {
            let info = RegistryInfo {
                location: r.source.as_ref().map(|p| p.display().to_string()),
                entries: r.entries().len(),
                rejected: r.rejected.len(),
                error: None,
            };
            (Some(r), info)
        }
        Err(e) => (
            None,
            RegistryInfo {
                location: None,
                entries: 0,
                rejected: 0,
                error: Some(e.to_string()),
            },
        ),
    };
    let self_identity = self_identity(repo_dir, registry.as_ref());
    let rows = build_rows(&scans, registry.as_ref(), &self_identity);
    let mut totals = Totals {
        repos: rows.len(),
        ..Totals::default()
    };
    for r in &rows {
        match r.mapping {
            "mapped" | "former_name" => totals.mapped += 1,
            "ambiguous" => totals.ambiguous += 1,
            _ => totals.unmapped += 1,
        }
        totals.counts.critical += r.counts.critical;
        totals.counts.high += r.counts.high;
        totals.counts.medium += r.counts.medium;
        totals.counts.low += r.counts.low;
        totals.counts.other += r.counts.other;
    }
    Ok(Report {
        source: SourceInfo {
            kind: source.kind(),
            location: source.location(),
        },
        registry: registry_info,
        self_identity,
        rows,
        skipped,
        totals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    fn run(registry: &Path) -> Report {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // The repo dir is the fixtures dir: it holds no chora deed.
        rt.block_on(report(
            &ScanSource::Fixture(fixtures().join("scans")),
            registry,
            &fixtures(),
        ))
        .unwrap()
    }

    #[test]
    fn rows_are_keyed_by_chora_id_with_self_first() {
        let r = run(&fixtures().join("chora-registry_praxis.deed"));
        assert_eq!(r.source.kind, "fixture");
        assert_eq!(r.registry.entries, 2);
        assert_eq!(r.self_identity.source, "registry");
        let first = &r.rows[0];
        assert!(first.is_self);
        assert_eq!(first.name, "panll");
        assert_eq!(
            first.uuid.as_ref().map(ChoraId::as_str),
            Some("7c88fa4f-896d-8d24-8389-196be4697013")
        );
        assert_eq!(first.mapping, "mapped");
        assert_eq!(
            (first.counts.critical, first.counts.high, first.total),
            (1, 1, 4)
        );
        let standards = r.rows.iter().find(|x| x.name == "standards").unwrap();
        assert_eq!(standards.owner.as_deref(), Some("metadatastician"));
        assert!(!standards.is_self);
        let unmapped = r.rows.iter().find(|x| x.name == "not-in-registry").unwrap();
        assert_eq!(
            (unmapped.mapping, unmapped.uuid.is_none()),
            ("unmapped", true)
        );
        assert_eq!(
            (r.totals.repos, r.totals.mapped, r.totals.unmapped),
            (3, 2, 1)
        );
        assert_eq!(r.totals.counts.total(), 7);
        assert_eq!(r.skipped.len(), 1);
    }

    #[test]
    fn without_a_registry_every_row_is_unmapped_and_says_why() {
        let r = run(Path::new("/no/such/registry"));
        assert!(r
            .registry
            .error
            .as_deref()
            .unwrap()
            .contains("PANLL_CHORA_REGISTRY"));
        assert!(r
            .rows
            .iter()
            .all(|x| x.mapping == "unmapped" && x.uuid.is_none()));
        assert_eq!(r.self_identity.source, "none");
        // panll's row is still found, by name.
        assert!(r.rows[0].is_self && r.rows[0].name == "panll");
    }

    #[test]
    fn a_former_name_maps_to_the_current_record() {
        let reg = Registry::from_seed_text(concat!(
            ";; SPDX-License-Identifier: MPL-2.0\n",
            "(praxis-deed :schema-version \"1.0.0\" :canonical-name \"t\"\n",
            "  (repo :name \"chora-registry\" :owner \"hyperpolymath\"\n",
            "        :uuid #uuid\"a65b74d8-351a-89d9-a38d-aea470863b03\"\n",
            "        (former :generation 1 :path \"hyperpolymath/gv-clade-index\")))\n",
        ))
        .unwrap();
        let scan = RepoScan {
            repo_name: "gv-clade-index".into(),
            counts: SeverityCounts::default(),
            schema_version: None,
            origin: "x".into(),
        };
        let none = SelfIdentity {
            uuid: None,
            source: "none",
            note: None,
        };
        let row = &build_rows(&[scan], Some(&reg), &none)[0];
        assert_eq!(row.mapping, "former_name");
        assert_eq!(row.registered_name.as_deref(), Some("chora-registry"));
        assert_eq!(
            row.uuid.as_ref().map(ChoraId::as_str),
            Some("a65b74d8-351a-89d9-a38d-aea470863b03")
        );
    }

    #[test]
    fn a_deed_in_the_checkout_wins_over_the_registry() {
        let dir = std::env::temp_dir().join(format!("panll-self-deed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("panll_chora.deed"),
            ";; SPDX-License-Identifier: MPL-2.0\n(repo-deed :schema-version \"1.0.0\" \
             :canonical-name \"panll\" :repo-uuid #u8\"gv-clade-index:github.com/hyperpolymath/panll\")\n",
        )
        .unwrap();
        let id = self_identity(&dir, None);
        assert_eq!(id.source, "deed");
        assert_eq!(
            id.uuid.as_ref().map(ChoraId::as_str),
            Some("7c88fa4f-896d-8d24-8389-196be4697013")
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
