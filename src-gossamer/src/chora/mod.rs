// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! Chora identity: the repo deed reader and the estate registry map.
//!
//! PanLL keys every repo by its chora id, the `:repo-uuid` of its
//! `<repo>_chora.deed`, with the repo name as a label only (owner decision
//! 2026-12-24). This module reads that id:
//!
//! - [`deed`] parses a DEED document under `deed.abnf` v2.0.0
//!   (`metadatastician/standards`, `1-formats/deed/spec/abnf/`).
//! - [`read_chora_deed`] reads a repo deed's `:repo-uuid`,
//!   `:canonical-name` and `(identity :owner …)`.
//! - [`registry`] maps repo names to ids from the chora-registry seed
//!   (`hyperpolymath/chora-registry`, formerly `gv-clade-index`), so repos
//!   whose own deed PanLL cannot read can still be keyed. A name the registry
//!   does not hold is reported as unmapped, never guessed.
//!
//! Identity fields (CHORA-SPEC 7.1, owner ruling Q2): an id is the opaque
//! `#uuid"…"` literal of version 8, or a `#u8"domain:name"` literal, which
//! computes to the same v8 id (ADR-008 profile C). A `#u5` literal, or a
//! version 5 inside `#uuid`, is an error there, and is reported, not read.

pub mod deed;
pub mod registry;

use deed::Value;
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

/// A chora id: a version 8, variant 10 UUID in lowercase 8-4-4-4-12 form.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct ChoraId(String);

impl ChoraId {
    /// The id as text, e.g. `7c88fa4f-896d-8d24-8389-196be4697013`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The ADR-008 profile C id of a `#u8` body: bytes 0..15 of
    /// SHA-256(body), with version 8 and variant 10 set.
    pub fn from_u8_preimage(body: &str) -> Result<ChoraId, IdError> {
        if deed::u8_domain(body).is_none() {
            return Err(IdError::BadU8(body.to_string()));
        }
        let digest = Sha256::digest(body.as_bytes());
        let mut b = [0u8; 16];
        b.copy_from_slice(&digest[..16]);
        b[6] = (b[6] & 0x0f) | 0x80;
        b[8] = (b[8] & 0x3f) | 0x80;
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        Ok(ChoraId(format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        )))
    }

    /// Read the value of an identity field.
    pub fn from_identity_value(value: &Value) -> Result<ChoraId, IdError> {
        match value {
            Value::Uuid(s) => {
                if s.as_bytes().get(14) == Some(&b'8') {
                    Ok(ChoraId(s.clone()))
                } else {
                    Err(IdError::V5Identity(s.clone()))
                }
            }
            Value::U8(body) => ChoraId::from_u8_preimage(body),
            Value::U5(body) => Err(IdError::U5Identity(body.clone())),
            other => Err(IdError::NotAnId(format!("{other:?}"))),
        }
    }
}

impl fmt::Display for ChoraId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why an identity field could not be read as a chora id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdError {
    /// `#u5"…"` in an identity field (CHORA-SPEC T30 `u5-identity`).
    U5Identity(String),
    /// A version 5 `#uuid` in an identity field (T30 `v5-identity`).
    V5Identity(String),
    /// A `#u8` body without a `domain:` prefix.
    BadU8(String),
    /// Not an id literal at all.
    NotAnId(String),
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdError::U5Identity(b) => write!(
                f,
                "u5-identity: #u5\"{b}\" is an error in an identity field (CHORA-SPEC 7.1, Q2); \
                 the id must be #uuid (v8) or #u8"
            ),
            IdError::V5Identity(s) => write!(
                f,
                "v5-identity: #uuid\"{s}\" is version 5; an identity field carries version 8"
            ),
            IdError::BadU8(b) => write!(f, "#u8\"{b}\" has no `domain:` prefix"),
            IdError::NotAnId(v) => write!(f, "expected #uuid\"…\" or #u8\"…\", found {v}"),
        }
    }
}

impl std::error::Error for IdError {}

/// What a repo deed says the repo is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RepoIdentity {
    /// `:repo-uuid`.
    pub uuid: ChoraId,
    /// `:canonical-name`: the repo's name. A label, never a key.
    pub name: String,
    /// `(identity :owner …)`, when present.
    pub owner: Option<String>,
    /// `(identity :prefixed-name …)`, when present.
    pub prefixed_name: Option<String>,
    /// The id was written as `#u8` (CHORA-SPEC Q2a: transitional, and the
    /// birth path in its body is a T31 warning).
    pub written_as_u8: bool,
}

/// Why a chora deed could not be read.
#[derive(Debug)]
pub enum ChoraError {
    Io(std::io::Error),
    /// The file name does not dispatch to `repo-deed`.
    NotAChoraFile(String),
    Parse(deed::ParseError),
    /// The form's head is not `repo-deed`.
    WrongHead(String),
    /// A required field is absent or of the wrong kind.
    Missing(&'static str),
    Id(IdError),
}

impl fmt::Display for ChoraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChoraError::Io(e) => write!(f, "cannot read deed: {e}"),
            ChoraError::NotAChoraFile(n) => {
                write!(
                    f,
                    "`{n}` is not a repo chora deed (expected `<repo>_chora.deed`)"
                )
            }
            ChoraError::Parse(e) => write!(f, "deed parse error at {e}"),
            ChoraError::WrongHead(h) => write!(f, "expected a repo-deed, found `{h}`"),
            ChoraError::Missing(k) => write!(f, "repo-deed has no valid {k}"),
            ChoraError::Id(e) => write!(f, ":repo-uuid: {e}"),
        }
    }
}

impl std::error::Error for ChoraError {}

/// Whether `file` names a repo chora deed. Dispatch is exact-stem-first:
/// `estate_chora.deed` is an estate-deed, not a repo's.
fn is_repo_chora_file(file: &str) -> bool {
    file.strip_suffix("_chora.deed")
        .is_some_and(|stem| !stem.is_empty() && stem != "estate")
}

/// Read `<repo>_chora.deed` at `path`.
pub fn read_chora_deed(path: &Path) -> Result<RepoIdentity, ChoraError> {
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_repo_chora_file(&file) {
        return Err(ChoraError::NotAChoraFile(file));
    }
    let text = std::fs::read_to_string(path).map_err(ChoraError::Io)?;
    parse_repo_identity(&text)
}

/// Read a repo deed's identity from its text.
pub fn parse_repo_identity(text: &str) -> Result<RepoIdentity, ChoraError> {
    let d = deed::parse(text).map_err(ChoraError::Parse)?;
    let form = &d.form;
    if form.head != "repo-deed" {
        return Err(ChoraError::WrongHead(form.head.clone()));
    }
    let id_value = form
        .field("repo-uuid")
        .ok_or(ChoraError::Missing(":repo-uuid"))?;
    let uuid = ChoraId::from_identity_value(id_value).map_err(ChoraError::Id)?;
    let name = form
        .field("canonical-name")
        .and_then(Value::as_str)
        .ok_or(ChoraError::Missing(":canonical-name"))?
        .to_string();
    let identity = form.clause("identity");
    let text_of = |key: &str| {
        identity
            .and_then(|c| c.field(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    Ok(RepoIdentity {
        uuid,
        name,
        owner: text_of("owner"),
        prefixed_name: text_of("prefixed-name"),
        written_as_u8: matches!(id_value, Value::U8(_)),
    })
}

/// Read the chora deed in a repo checkout, if it has one: the
/// `<repo>_chora.deed` file at its root.
pub fn read_repo_dir(dir: &Path) -> Option<Result<RepoIdentity, ChoraError>> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut found: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| is_repo_chora_file(&n.to_string_lossy()))
                .unwrap_or(false)
        })
        .collect();
    found.sort();
    found.first().map(|p| read_chora_deed(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANLL_ID: &str = "7c88fa4f-896d-8d24-8389-196be4697013";

    fn repo_deed(id: &str) -> String {
        format!(
            ";; SPDX-License-Identifier: MPL-2.0\n\
             (repo-deed\n  :schema-version \"1.0.0\"\n  :canonical-name \"panll\"\n  \
             :repo-uuid {id}\n  \
             (identity :owner \"hyperpolymath\" :primary-forge github :prefixed-name \"nl-panll\"))\n"
        )
    }

    #[test]
    fn u8_preimages_compute_the_registered_ids() {
        // Both ids are the ones chora-registry and rsr-template-repo record.
        let cases = [
            ("gv-clade-index:github.com/hyperpolymath/panll", PANLL_ID),
            (
                "gv-clade-index:github.com/hyperpolymath/rsr-template-repo",
                "8e515699-3fb9-8785-8883-ef2a100c2e02",
            ),
        ];
        for (body, want) in cases {
            assert_eq!(ChoraId::from_u8_preimage(body).unwrap().as_str(), want);
        }
    }

    #[test]
    fn reads_an_opaque_uuid_deed() {
        let id = parse_repo_identity(&repo_deed(&format!("#uuid\"{PANLL_ID}\""))).unwrap();
        assert_eq!(id.uuid.as_str(), PANLL_ID);
        assert_eq!(id.name, "panll");
        assert_eq!(id.owner.as_deref(), Some("hyperpolymath"));
        assert_eq!(id.prefixed_name.as_deref(), Some("nl-panll"));
        assert!(!id.written_as_u8);
    }

    #[test]
    fn reads_a_u8_deed_to_the_same_id() {
        let text = repo_deed("#u8\"gv-clade-index:github.com/hyperpolymath/panll\"");
        let id = parse_repo_identity(&text).unwrap();
        assert_eq!(id.uuid.as_str(), PANLL_ID);
        assert!(id.written_as_u8);
    }

    #[test]
    fn surfaces_u5_and_v5_identity_as_errors() {
        let err =
            parse_repo_identity(&repo_deed("#u5\"github.com/hyperpolymath/panll\"")).unwrap_err();
        assert!(
            matches!(err, ChoraError::Id(IdError::U5Identity(_))),
            "{err}"
        );
        assert!(err.to_string().contains("u5-identity"));
        // The same id with the version nibble set to 5.
        let v5 = PANLL_ID.replacen("-8d24-", "-5d24-", 1);
        let err = parse_repo_identity(&repo_deed(&format!("#uuid\"{v5}\""))).unwrap_err();
        assert!(
            matches!(err, ChoraError::Id(IdError::V5Identity(_))),
            "{err}"
        );
        let err = parse_repo_identity(&repo_deed("\"7c88fa4f\"")).unwrap_err();
        assert!(matches!(err, ChoraError::Id(IdError::NotAnId(_))), "{err}");
    }

    #[test]
    fn requires_head_id_and_name() {
        let text = repo_deed(&format!("#uuid\"{PANLL_ID}\"")).replace("repo-deed", "praxis-deed");
        assert!(matches!(
            parse_repo_identity(&text),
            Err(ChoraError::WrongHead(_))
        ));
        let text = ";; SPDX-License-Identifier: MPL-2.0\n(repo-deed :schema-version \"1\" :canonical-name \"x\")\n";
        assert!(matches!(
            parse_repo_identity(text),
            Err(ChoraError::Missing(":repo-uuid"))
        ));
        let text = format!(
            ";; SPDX-License-Identifier: MPL-2.0\n(repo-deed :schema-version \"1\" :repo-uuid #uuid\"{PANLL_ID}\")\n"
        );
        assert!(matches!(
            parse_repo_identity(&text),
            Err(ChoraError::Missing(":canonical-name"))
        ));
    }

    #[test]
    fn dispatches_on_the_file_name() {
        let dir = std::env::temp_dir().join(format!("panll-chora-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("panll_chora.deed");
        std::fs::write(&good, repo_deed(&format!("#uuid\"{PANLL_ID}\""))).unwrap();
        assert_eq!(read_chora_deed(&good).unwrap().uuid.as_str(), PANLL_ID);
        assert_eq!(read_repo_dir(&dir).unwrap().unwrap().name, "panll");
        let estate = dir.join("estate_chora.deed");
        std::fs::write(&estate, "x").unwrap();
        assert!(matches!(
            read_chora_deed(&estate),
            Err(ChoraError::NotAChoraFile(_))
        ));
        // It sorts before `panll_chora.deed` and must not mask it.
        assert_eq!(read_repo_dir(&dir).unwrap().unwrap().name, "panll");
        assert!(matches!(
            read_chora_deed(&dir.join("PANELS.a2ml")),
            Err(ChoraError::NotAChoraFile(_))
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Reads real deeds when `PANLL_REAL_DEEDS` lists their paths
    /// (colon-separated). Run by hand against estate checkouts.
    #[test]
    fn reads_real_deeds_when_given() {
        let Ok(paths) = std::env::var("PANLL_REAL_DEEDS") else {
            return;
        };
        for p in paths.split(':').filter(|p| !p.is_empty()) {
            let id = read_chora_deed(Path::new(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
            eprintln!("{p}: {} {}", id.uuid, id.name);
        }
    }
}
