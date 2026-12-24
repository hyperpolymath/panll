// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>
//
// panll_host.js: the PanLL host primitives for the AffineScript panels.
//
// Host carve-out, as with affinescript-tea's tea_host.js: AffineScript has
// no Gossamer binding yet, so this file implements the `extern fn`s the
// panels declare (the Bun-ESM backend lowers an unknown extern to a call of
// the same-named global). It only moves bytes: what a response means, and
// what counts as an error, is decided in AffineScript. Load it before the
// compiled panel module.

const g = globalThis;

/** The Gossamer IPC bridge, or undefined outside the desktop window. */
function bridge() {
  return typeof g.__gossamer_invoke === "function" ? g.__gossamer_invoke : undefined;
}

/**
 * `panll_invoke(name, k)`: call backend command `name` with no arguments and
 * hand `k` the JSON text of the response envelope. A transport failure is
 * handed over as an error envelope, so the panel always hears back.
 */
function panll_invoke(name, k) {
  const invoke = bridge();
  if (!invoke) {
    k(JSON.stringify({ ok: false, error: `no Gossamer IPC bridge: "${name}" needs the PanLL desktop window` }));
    return null;
  }
  invoke(name, {}).then(
    (envelope) => k(typeof envelope === "string" ? envelope : JSON.stringify(envelope)),
    (err) => k(JSON.stringify({ ok: false, error: `IPC transport: ${err && err.message ? err.message : String(err)}` })),
  );
  return null;
}

if ("panll_invoke" in g && g.panll_invoke !== panll_invoke) {
  throw new Error("panll_host: global panll_invoke is already defined");
}
g.panll_invoke = panll_invoke;
