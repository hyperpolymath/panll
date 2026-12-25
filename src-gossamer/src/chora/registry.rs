// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! The estate registry, read as a name → chora id map.
//!
//! Source: the registry seed of `hyperpolymath/chora-registry` (formerly
//! `gv-clade-index`), `verisim/seed/chora-registry_praxis.deed`. It is the
//! hand-edited register of repo identities and is authoritative for them;
//! `worker/data/repos.json` there is generated from it. Each record is
//!
//! ```text
//! (repo :name "panll" :owner "hyperpolymath"
//!       :uuid #uuid"7c88fa4f-…" :minted-in gv-clade-index
//!       (former :generation 1 :path "owner/old-name" :until "…")
//!       (alias :uuid #uuid"…" :minted-in gv-clade-index))
//! ```
//!
//! A name that the registry does not hold is [`Resolution::Unmapped`]. A
//! name held by two records is [`Resolution::Ambiguous`]. Neither is ever
//! resolved by guessing.

use super::deed::{self, Value};
use super::ChoraId;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Where the seed sits inside a chora-registry checkout.
pub const SEED_IN_CHECKOUT: &str = "verisim/seed/chora-registry_praxis.deed";

/// One registered repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub uuid: ChoraId,
    pub name: String,
    pub owner: String,
    /// The domain the id was minted in (`gv-clade-index` or `chora-registry`).
    pub minted_in: Option<String>,
    /// Earlier `owner/name` paths, from `(former :path …)`.
    pub former_paths: Vec<String>,
    /// Earlier ids, from `(alias :uuid …)`.
    pub alias_ids: Vec<ChoraId>,
}

/// How a name resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Resolution {
    /// The registry holds the name as a repo's current name.
    Mapped { entry: Entry },
    /// The name is a former name of exactly one repo.
    FormerName { entry: Entry },
    /// More than one record carries the name; the caller must not pick one.
    Ambiguous { candidates: Vec<ChoraId> },
    /// The registry holds no repo of that name.
    Unmapped,
}

impl Resolution {
    /// The id, when the name resolved to exactly one repo.
    pub fn uuid(&self) -> Option<&ChoraId> {
        match self {
            Resolution::Mapped { entry } | Resolution::FormerName { entry } => Some(&entry.uuid),
            _ => None,
        }
    }
}

/// A seed record that could not be read. The rest of the seed still loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rejected {
    pub name: Option<String>,
    pub reason: String,
}

/// The loaded registry.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Registry {
    /// Where it was loaded from.
    pub source: Option<PathBuf>,
    entries: Vec<Entry>,
    /// Records skipped, with the reason (e.g. a `#u5` id).
    pub rejected: Vec<Rejected>,
    #[serde(skip)]
    by_name: BTreeMap<String, Vec<usize>>,
    #[serde(skip)]
    by_former: BTreeMap<String, Vec<usize>>,
}

/// Why the registry could not be loaded at all.
#[derive(Debug)]
pub enum RegistryError {
    NotFound(PathBuf),
    Io(PathBuf, std::io::Error),
    Parse(PathBuf, deed::ParseError),
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::NotFound(p) => write!(
                f,
                "chora-registry seed not found at {} (set PANLL_CHORA_REGISTRY to a chora-registry checkout or its seed deed)",
                p.display()
            ),
            RegistryError::Io(p, e) => write!(f, "cannot read {}: {e}", p.display()),
            RegistryError::Parse(p, e) => write!(f, "{}:{e}", p.display()),
        }
    }
}

impl std::error::Error for RegistryError {}

impl Registry {
    /// Parse a seed deed's text.
    pub fn from_seed_text(text: &str) -> Result<Registry, deed::ParseError> {
        let d = deed::parse(text)?;
        let mut reg = Registry::default();
        if d.form.head != "praxis-deed" {
            return Err(deed::ParseError {
                line: 1,
                col: 1,
                message: format!(
                    "the registry seed must be a praxis-deed, found `{}`",
                    d.form.head
                ),
            });
        }
        for record in d.form.clauses("repo") {
            let name = record
                .field("name")
                .and_then(Value::as_str)
                .map(str::to_string);
            let reject = |reason: String| Rejected {
                name: name.clone(),
                reason,
            };
            let Some(name_s) = name.clone() else {
                reg.rejected
                    .push(reject("record has no :name string".into()));
                continue;
            };
            let Some(owner) = record.field("owner").and_then(Value::as_str) else {
                reg.rejected
                    .push(reject("record has no :owner string".into()));
                continue;
            };
            let uuid = match record.field("uuid").map(ChoraId::from_identity_value) {
                Some(Ok(id)) => id,
                Some(Err(e)) => {
                    reg.rejected.push(reject(e.to_string()));
                    continue;
                }
                None => {
                    reg.rejected.push(reject("record has no :uuid".into()));
                    continue;
                }
            };
            let former_paths = record
                .clauses("former")
                .filter_map(|c| c.field("path").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            let alias_ids = record
                .clauses("alias")
                .filter_map(|c| c.field("uuid"))
                .filter_map(|v| ChoraId::from_identity_value(v).ok())
                .collect();
            reg.entries.push(Entry {
                uuid,
                name: name_s,
                owner: owner.to_string(),
                minted_in: record
                    .field("minted-in")
                    .and_then(Value::as_sym)
                    .map(str::to_string),
                former_paths,
                alias_ids,
            });
        }
        reg.index();
        Ok(reg)
    }

    /// Load from a path that is either the seed deed or a chora-registry
    /// checkout containing it.
    pub fn load(path: &Path) -> Result<Registry, RegistryError> {
        let seed = if path.is_dir() {
            path.join(SEED_IN_CHECKOUT)
        } else {
            path.to_path_buf()
        };
        if !seed.is_file() {
            return Err(RegistryError::NotFound(seed));
        }
        let text =
            std::fs::read_to_string(&seed).map_err(|e| RegistryError::Io(seed.clone(), e))?;
        let mut reg =
            Registry::from_seed_text(&text).map_err(|e| RegistryError::Parse(seed.clone(), e))?;
        reg.source = Some(seed);
        Ok(reg)
    }

    /// Load from `PANLL_CHORA_REGISTRY`, else `~/hyperpolymath/chora-registry`.
    pub fn from_env() -> Result<Registry, RegistryError> {
        Registry::load(&default_location())
    }

    fn index(&mut self) {
        self.by_name.clear();
        self.by_former.clear();
        for (i, e) in self.entries.iter().enumerate() {
            self.by_name.entry(e.name.clone()).or_default().push(i);
            for path in &e.former_paths {
                let former = path.rsplit('/').next().unwrap_or(path).to_string();
                if former != e.name {
                    self.by_former.entry(former).or_default().push(i);
                }
            }
        }
    }

    /// Every registered repo.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Resolve a repo name (as Hypatia names its scan files).
    ///
    /// Current and former names are matched together: a name one repo gave up
    /// and another took is carried by both records, so it is ambiguous.
    pub fn resolve(&self, name: &str) -> Resolution {
        let current = self
            .by_name
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let former = self
            .by_former
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let hits: BTreeSet<usize> = current.iter().chain(former).copied().collect();
        match hits.first() {
            None => Resolution::Unmapped,
            Some(&i) if hits.len() == 1 => {
                let entry = self.entries[i].clone();
                if current.is_empty() {
                    Resolution::FormerName { entry }
                } else {
                    Resolution::Mapped { entry }
                }
            }
            Some(_) => Resolution::Ambiguous {
                candidates: hits.iter().map(|&i| self.entries[i].uuid.clone()).collect(),
            },
        }
    }

    /// The record that holds `id`, as its id or as an alias.
    pub fn by_id(&self, id: &ChoraId) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| &e.uuid == id || e.alias_ids.contains(id))
    }
}

/// `PANLL_CHORA_REGISTRY`, else `~/hyperpolymath/chora-registry`.
pub fn default_location() -> PathBuf {
    if let Ok(p) = std::env::var("PANLL_CHORA_REGISTRY") {
        return PathBuf::from(p);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("hyperpolymath")
        .join("chora-registry")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = concat!(
        ";; SPDX-License-Identifier: MPL-2.0\n",
        "(praxis-deed\n",
        "  :schema-version  \"1.0.0\"\n",
        "  :canonical-name  \"chora-registry-seed\"\n",
        "  :beholding-chora #uuid\"0889b37b-defb-831f-973c-e119500db00e\"\n",
        "  (repo :name \"panll\" :owner \"hyperpolymath\"\n",
        "        :uuid #uuid\"7c88fa4f-896d-8d24-8389-196be4697013\" :minted-in gv-clade-index\n",
        "        (lineage :type standalone)\n",
        "        (placement :scheme clade-12 :category nl :primary #t))\n",
        "  (repo :name \"chora-registry\" :owner \"hyperpolymath\"\n",
        "        :uuid #uuid\"a65b74d8-351a-89d9-a38d-aea470863b03\" :minted-in gv-clade-index\n",
        "        (former :generation 1 :path \"hyperpolymath/gv-clade-index\" :until \"2026-11-14\")\n",
        "        (alias :uuid #uuid\"11111111-1111-8111-8111-111111111111\" :minted-in gv-clade-index))\n",
        "  (repo :name \"twin\" :owner \"hyperpolymath\"\n",
        "        :uuid #uuid\"22222222-2222-8222-8222-222222222222\")\n",
        "  (repo :name \"twin\" :owner \"metadatastician\"\n",
        "        :uuid #uuid\"33333333-3333-8333-8333-333333333333\")\n",
        "  (repo :name \"legacy\" :owner \"hyperpolymath\" :uuid #u5\"github.com/hyperpolymath/legacy\")\n",
        "  (repo :name \"by-preimage\" :owner \"hyperpolymath\"\n",
        "        :uuid #u8\"gv-clade-index:github.com/hyperpolymath/rsr-template-repo\"))\n",
    );

    fn reg() -> Registry {
        Registry::from_seed_text(SEED).expect("seed parses")
    }

    #[test]
    fn maps_current_names_to_ids() {
        let r = reg();
        assert_eq!(
            r.resolve("panll").uuid().map(ChoraId::as_str),
            Some("7c88fa4f-896d-8d24-8389-196be4697013")
        );
        match r.resolve("panll") {
            Resolution::Mapped { entry } => {
                assert_eq!(entry.owner, "hyperpolymath");
                assert_eq!(entry.minted_in.as_deref(), Some("gv-clade-index"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            r.resolve("by-preimage").uuid().map(ChoraId::as_str),
            Some("8e515699-3fb9-8785-8883-ef2a100c2e02")
        );
    }

    #[test]
    fn unmapped_is_explicit() {
        assert_eq!(reg().resolve("no-such-repo"), Resolution::Unmapped);
        assert_eq!(Resolution::Unmapped.uuid(), None);
    }

    #[test]
    fn former_names_and_aliases_resolve_to_the_same_record() {
        let r = reg();
        match r.resolve("gv-clade-index") {
            Resolution::FormerName { entry } => assert_eq!(entry.name, "chora-registry"),
            other => panic!("{other:?}"),
        }
        let alias = ChoraId::from_identity_value(&Value::Uuid(
            "11111111-1111-8111-8111-111111111111".into(),
        ))
        .unwrap();
        assert_eq!(
            r.by_id(&alias).map(|e| e.name.as_str()),
            Some("chora-registry")
        );
    }

    #[test]
    fn a_shared_name_is_ambiguous_not_guessed() {
        match reg().resolve("twin") {
            Resolution::Ambiguous { candidates } => assert_eq!(candidates.len(), 2),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_former_name_another_repo_took_is_ambiguous() {
        let r = Registry::from_seed_text(concat!(
            ";; SPDX-License-Identifier: MPL-2.0\n",
            "(praxis-deed :schema-version \"1\"\n",
            "  (repo :name \"new-name\" :owner \"o\"\n",
            "        :uuid #uuid\"22222222-2222-8222-8222-222222222222\"\n",
            "        (former :path \"o/reused\")\n",
            "        (former :path \"p/reused\")\n",
            "        (former :path \"o/only-once\")\n",
            "        (former :path \"p/only-once\"))\n",
            "  (repo :name \"reused\" :owner \"o\"\n",
            "        :uuid #uuid\"33333333-3333-8333-8333-333333333333\"))\n",
        ))
        .expect("seed parses");
        match r.resolve("reused") {
            Resolution::Ambiguous { candidates } => assert_eq!(candidates.len(), 2),
            other => panic!("{other:?}"),
        }
        // Two former paths of one record are one match, not two.
        assert!(matches!(
            r.resolve("only-once"),
            Resolution::FormerName { .. }
        ));
    }

    #[test]
    fn a_u5_record_is_rejected_and_reported() {
        let r = reg();
        assert_eq!(r.resolve("legacy"), Resolution::Unmapped);
        let rej = r
            .rejected
            .iter()
            .find(|x| x.name.as_deref() == Some("legacy"))
            .unwrap();
        assert!(rej.reason.contains("u5-identity"), "{}", rej.reason);
    }

    #[test]
    fn a_missing_seed_is_a_loud_error() {
        let err = Registry::load(Path::new("/no/such/chora-registry")).unwrap_err();
        assert!(matches!(err, RegistryError::NotFound(_)));
        assert!(err.to_string().contains("PANLL_CHORA_REGISTRY"));
    }

    #[test]
    fn loads_from_a_checkout_directory() {
        let dir = std::env::temp_dir().join(format!("panll-registry-test-{}", std::process::id()));
        let seed = dir.join(SEED_IN_CHECKOUT);
        std::fs::create_dir_all(seed.parent().unwrap()).unwrap();
        std::fs::write(&seed, SEED).unwrap();
        let r = Registry::load(&dir).unwrap();
        assert_eq!(r.source.as_deref(), Some(seed.as_path()));
        assert_eq!(r.entries().len(), 5);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Loads the real seed when `PANLL_REAL_REGISTRY` points at it.
    #[test]
    fn loads_the_real_seed_when_given() {
        let Ok(p) = std::env::var("PANLL_REAL_REGISTRY") else {
            return;
        };
        let r = Registry::load(Path::new(&p)).unwrap_or_else(|e| panic!("{e}"));
        eprintln!(
            "{} entries, {} rejected",
            r.entries().len(),
            r.rejected.len()
        );
        assert!(r.resolve("panll").uuid().is_some());
        assert!(r.rejected.is_empty(), "{:#?}", r.rejected);
    }
}
