// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>

//! Where the desktop window's page comes from.
//!
//! The Gossamer window opened blank: `main.rs` never navigated it anywhere.
//! It now loads [`start_url`], which by default is the frontend served by
//! the backend's own HTTP server on 127.0.0.1:8000 (the groove server, which
//! already owns that port) under `/public/`. That matches `devUrl` in
//! `gossamer.conf.json`.
//!
//! - `PANLL_FRONTEND_URL` overrides the whole URL (e.g. an external dev
//!   server).
//! - `PANLL_FRONTEND_DIR` sets the directory served under `/public/`.
//!   Without it, the `public/` directory of this source tree is served,
//!   which is right for `cargo run` and is a dev default only.

use std::path::{Component, Path, PathBuf};

/// The URL prefix the frontend directory is served under.
pub const PUBLIC_PREFIX: &str = "/public/";

/// The page the window opens.
pub fn start_url() -> String {
    std::env::var("PANLL_FRONTEND_URL")
        .unwrap_or_else(|_| format!("http://127.0.0.1:8000{PUBLIC_PREFIX}index.html"))
}

/// The directory served under `/public/`.
pub fn frontend_dir() -> PathBuf {
    std::env::var("PANLL_FRONTEND_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("public"))
}

/// Map a request path to a file under `dir`, or `None` if it is outside
/// `/public/`, climbs out with `..`, or names no regular file. A path that
/// ends in `/` maps to its `index.html`.
pub fn resolve(dir: &Path, request_path: &str) -> Option<PathBuf> {
    let path = request_path.split(['?', '#']).next().unwrap_or_default();
    let rel = path.strip_prefix(PUBLIC_PREFIX)?;
    let decoded = percent_decode(rel)?;
    let mut rel_path = PathBuf::new();
    for part in Path::new(&decoded).components() {
        match part {
            Component::Normal(p) => rel_path.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if rel_path.as_os_str().is_empty() || decoded.ends_with('/') {
        rel_path.push("index.html");
    }
    let root = dir.canonicalize().ok()?;
    let file = root.join(rel_path).canonicalize().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

/// The `Content-Type` for a served file.
pub fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "wasm" => "application/wasm",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let text = String::from_utf8(out).ok()?;
    // A decoded NUL or backslash has no business in a served path.
    (!text.contains('\0') && !text.contains('\\')).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A site of the calling test's own: tests run in parallel and each one
    /// removes its directory when it ends.
    fn site(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("panll-frontend-test-{test}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("panes")).unwrap();
        std::fs::write(dir.join("index.html"), "<p>hi</p>").unwrap();
        std::fs::write(dir.join("panes/a b.js"), "export {}").unwrap();
        dir
    }

    #[test]
    fn serves_files_under_public() {
        let dir = site("serves");
        let root = dir.canonicalize().unwrap();
        assert_eq!(
            resolve(&dir, "/public/index.html"),
            Some(root.join("index.html"))
        );
        assert_eq!(resolve(&dir, "/public/"), Some(root.join("index.html")));
        assert_eq!(
            resolve(&dir, "/public/index.html?v=1"),
            Some(root.join("index.html"))
        );
        assert_eq!(
            resolve(&dir, "/public/panes/a%20b.js"),
            Some(root.join("panes/a b.js"))
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn refuses_everything_else() {
        let dir = site("refuses");
        for bad in [
            "/index.html",
            "/public/../Cargo.toml",
            "/public/%2e%2e/Cargo.toml",
            "/public/panes/../../x",
            "/public//etc/passwd",
            "/public/missing.js",
            "/public/panes",
            "/public/a%00b",
            "/public/a%5c..%5cb",
            "/public/%zz",
        ] {
            assert_eq!(resolve(&dir, bad), None, "{bad}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn names_content_types() {
        assert_eq!(
            content_type(Path::new("a.html")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            content_type(Path::new("a.js")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type(Path::new("a.wasm")), "application/wasm");
        assert_eq!(content_type(Path::new("a")), "application/octet-stream");
    }

    #[test]
    fn the_default_url_is_the_backend_server() {
        let _env = crate::test_env::lock();
        std::env::remove_var("PANLL_FRONTEND_URL");
        assert_eq!(start_url(), "http://127.0.0.1:8000/public/index.html");
        std::env::set_var("PANLL_FRONTEND_URL", "http://localhost:9999/x.html");
        assert_eq!(start_url(), "http://localhost:9999/x.html");
        std::env::remove_var("PANLL_FRONTEND_URL");
    }
}
