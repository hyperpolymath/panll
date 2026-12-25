// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 Jonathan D.A. Jewell (hyperpolymath) <j.d.a.jewell@open.ac.uk>
//
// Tests for the compiled AffineScript repo-health panel
// (src/ui/tea/RepoHealth.affine -> public/repo-health/RepoHealth.bun.js).
//
// Host-side harness (JavaScript only because it drives the compiled module
// from Bun): it loads the real affinescript-tea host runtime and the real
// panel against a minimal DOM, feeds it the envelope the Rust backend
// produces (tests/fixtures/repo-health-envelope.json, kept equal to the
// backend's output by repo_health::commands::tests), and reads the DOM back.
//
// Run: bun test tests/ui/

import { test, expect, beforeAll } from "bun:test";
import { readFileSync } from "node:fs";

// ── A minimal DOM: just the surface tea_host.js uses ──────────────────────

class FakeNode {
  constructor(tag) {
    this.tagName = tag;
    this.childNodes = [];
    this.parentNode = null;
    this.attrs = new Map();
    this.listeners = new Map();
    this.styles = new Map();
    this.style = {
      getPropertyValue: (k) => this.styles.get(k) ?? "",
      setProperty: (k, v) => this.styles.set(k, v),
      removeProperty: (k) => this.styles.delete(k),
    };
  }
  get nextSibling() {
    const sibs = this.parentNode ? this.parentNode.childNodes : [];
    return sibs[sibs.indexOf(this) + 1] ?? null;
  }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  setAttribute(k, v) { this.attrs.set(k, String(v)); }
  removeAttribute(k) { this.attrs.delete(k); }
  addEventListener(ev, f) { this.listeners.set(ev, f); }
  detach() {
    if (this.parentNode) {
      const sibs = this.parentNode.childNodes;
      sibs.splice(sibs.indexOf(this), 1);
      this.parentNode = null;
    }
  }
  appendChild(c) { c.detach(); c.parentNode = this; this.childNodes.push(c); return c; }
  append(...cs) { for (const c of cs) this.appendChild(c); }
  before(c) {
    c.detach();
    const sibs = this.parentNode.childNodes;
    sibs.splice(sibs.indexOf(this), 0, c);
    c.parentNode = this.parentNode;
  }
  remove() { this.detach(); }
  replaceWith(fresh) { this.before(fresh); this.detach(); }
  replaceChildren() { for (const c of [...this.childNodes]) c.detach(); }
  get textContent() {
    return this.tagName === "#text" ? this.data : this.childNodes.map((c) => c.textContent).join("");
  }
  all(pred, out = []) {
    if (pred(this)) out.push(this);
    for (const c of this.childNodes) c.all(pred, out);
    return out;
  }
}

const root = new FakeNode("div");
root.attrs.set("id", "app");
const frames = [];
globalThis.document = {
  querySelector: (sel) => (sel === "#app" ? root : null),
  createElement: (tag) => new FakeNode(tag),
  createElementNS: (_ns, tag) => new FakeNode(tag),
  createTextNode: (s) => Object.assign(new FakeNode("#text"), { data: s }),
};
globalThis.window = { addEventListener() {}, removeEventListener() {}, innerWidth: 1280, innerHeight: 800 };
globalThis.requestAnimationFrame = (f) => { frames.push(f); return frames.length; };
const flush = () => { while (frames.length) frames.shift()(0); };

// The backend: the panel's first command calls this.
const calls = [];
let reply = null;
globalThis.__gossamer_invoke = (name, payload) => {
  calls.push({ name, payload });
  return Promise.resolve(reply);
};

const envelope = JSON.parse(
  readFileSync(new URL("../fixtures/repo-health-envelope.json", import.meta.url), "utf8"),
);

let panel;
beforeAll(async () => {
  reply = envelope;
  await import("../../public/repo-health/tea_host.js");
  await import("../../public/repo-health/panll_host.js");
  panel = await import("../../public/repo-health/RepoHealth.bun.js");
  await new Promise((r) => setTimeout(r, 0));
  flush();
});

const rows = () => root.all((n) => n.tagName === "tr" && n.attrs.has("data-name"));

test("it asks the backend for repo_health_list on start", () => {
  expect(calls.map((c) => c.name)).toEqual(["repo_health_list"]);
});

test("rows are keyed by chora id, with panll's own row first", () => {
  const rs = rows();
  expect(rs.map((r) => r.attrs.get("data-name"))).toEqual(["panll", "standards", "not-in-registry"]);
  const self = rs[0];
  expect(self.attrs.get("class")).toBe("self");
  expect(self.attrs.get("data-uuid")).toBe("7c88fa4f-896d-8d24-8389-196be4697013");
  expect(self.textContent).toContain("this repo");
  // name, owner, id, critical, high, medium, low, other, total
  expect(self.childNodes.slice(3).map((td) => td.textContent)).toEqual(["1", "1", "1", "1", "0", "4"]);
});

test("a repo without a chora id is shown as unmapped, not given one", () => {
  const unmapped = rows().find((r) => r.attrs.get("data-name") === "not-in-registry");
  expect(unmapped.attrs.get("class")).toBe("unmapped");
  expect(unmapped.attrs.get("data-uuid")).toBe("");
  expect(unmapped.textContent).toContain("unmapped: not in the chora-registry");
});

test("the summary and provenance say where the data came from", () => {
  const text = root.textContent;
  expect(text).toContain("3 repos");
  expect(text).toContain("1 unmapped");
  expect(text).toContain("scans: fixture <checkout>/tests/fixtures/scans");
  expect(text).toContain("1 files skipped");
  expect(text).toContain("panll's id from registry");
});

test("a backend error is shown as an error, not as an empty list", () => {
  const s = panel.decode_response(JSON.stringify({ ok: false, error: "VeriSimDB cannot return scan content yet" }));
  expect(s.tag).toBe("Failed");
  expect(s.value).toBe("VeriSimDB cannot return scan content yet");
});

test("a malformed result fails the whole report", () => {
  const bad = structuredClone(envelope);
  delete bad.result.rows[1].counts.high;
  expect(panel.decode_response(JSON.stringify(bad)).tag).toBe("Failed");
  const wrongType = structuredClone(envelope);
  wrongType.result.rows[0].uuid = 7;
  expect(panel.decode_response(JSON.stringify(wrongType)).tag).toBe("Failed");
  expect(panel.decode_response("not json").value).toBe("the backend's response is not JSON");
  expect(panel.decode_response("{}").value).toBe("the backend's response is not an IPC envelope");
});

test("outside the desktop window the transport reports that, through the panel", () => {
  const got = [];
  const saved = globalThis.__gossamer_invoke;
  delete globalThis.__gossamer_invoke;
  globalThis.panll_invoke("repo_health_list", (s) => got.push(s));
  globalThis.__gossamer_invoke = saved;
  const s = panel.decode_response(got[0]);
  expect(s.tag).toBe("Failed");
  expect(s.value).toContain("needs the PanLL desktop window");
});
