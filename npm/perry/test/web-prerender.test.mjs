// Self-test for perry-web-prerender. No browser: a stand-in executable plays Chrome.
//
//   node npm/perry/test/web-prerender.test.mjs
import assert from "node:assert";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { findRoot, spliceSnapshot } from "../bin/web-prerender.mjs";

const SCRIPT = fileURLToPath(new URL("../bin/web-prerender.mjs", import.meta.url));
const PAGE = '<!DOCTYPE html><html><head><title>t</title></head><body>\n  <div id="perry-root"></div>\n  <script>const s = "</div>";</script>\n</body></html>';
const dir = mkdtempSync(join(tmpdir(), "perry-web-prerender-test-"));
let seq = 0;
const path = (name) => join(dir, ++seq + name);
const write = (name, content) => { const p = path(name); writeFileSync(p, content); return p; };
// A browser that prints `dom`, or runs `body` when one is given.
const browser = (dom, body = "process.stdout.write(" + JSON.stringify(dom) + ")") => {
  const p = write("-browser.cjs", "#!" + process.execPath + "\n" + body);
  chmodSync(p, 0o755);
  return p;
};
const rendered = (inner, after = "") => '<html><head><title>a <div id="perry-root"> title</title></head><body>\n  <div id="perry-root" style="width: 100%">' + inner + "</div>" + after + '\n  <script>const s = "</div>";</script>\n</body></html>';
const run = (...args) => spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8", timeout: 30000 });
const posix = { skip: process.platform === "win32" && "the stand-in browser is a shebang script" };

test("content that looks like markup or a replacement pattern is kept literally", posix, () => {
  for (const inner of [
    "<span>$&amp; $' $` $$ $1</span>",
    "<span>$& $' $` $$ $1</span>",
    "<span>&lt;/div&gt; &lt;script&gt;alert(1)&lt;/script&gt;</span>",
    '<span title="</div><script>" data-x=\'"</div>\'>a "quoted" \'one\'</span>',
    "<div><div>水稻 \u{1f33e}</div></div><!-- </div> -->",
    "<style>.a::after { content: \"</div>\" }</style><script>x('</div>')</script><textarea></div></textarea>",
    '<iframe srcdoc="<div>"></iframe><br><img alt="a > b">',
  ]) {
    const page = write(".html", PAGE), out = path(".html");
    const r = run(page, "--out", out, "--chrome", browser(rendered(inner, "<div data-perry-toast>toast</div>")));
    assert.equal(r.status, 0, r.stderr);
    assert.equal(readFileSync(out, "utf8"), PAGE.replace('<div id="perry-root"></div>', () => '<div id="perry-root" style="width: 100%" data-perry-prerendered>' + inner + "</div>"));
    assert.equal(readFileSync(page, "utf8"), PAGE);
  }
});

test("the root ends at its own close, whatever follows it", () => {
  assert.equal(findRoot('<div id="x"></div><div id="perry-root"><div>a</div></div><div>b</div>').inner, "<div>a</div>");
  assert.equal(findRoot('<!-- <div id="perry-root">no</div> --><div data-id="perry-root">no</div>'), undefined);
  assert.equal(findRoot('<div id="perry-root"><div>'), undefined);
  assert.equal(spliceSnapshot("<p></p>", { tag: "<div>", inner: "" }), undefined);
});

test("a browser that never finishes is killed, with what it started", posix, async () => {
  const pid = path(".pid");
  const stuck = browser("", `
const { spawn } = require("node:child_process");
const helper = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { stdio: "inherit" });
require("node:fs").writeFileSync(${JSON.stringify(pid)}, String(helper.pid));
setInterval(() => {}, 1000);`);
  const out = path(".html"), start = Date.now();
  const r = run(write(".html", PAGE), "--out", out, "--chrome", stuck, "--timeout", "2");
  assert.equal(r.status, 1);
  assert.match(r.stderr, /did not finish within 2 seconds/);
  assert.ok(Date.now() - start < 20000);
  assert.ok(!existsSync(out));
  // A killed orphan stays visible until init reaps it.
  const gone = () => { try { process.kill(Number(readFileSync(pid, "utf8")), 0); return false; } catch { return true; } };
  for (let i = 0; i < 50 && !gone(); i++) await new Promise((done) => setTimeout(done, 100));
  assert.ok(gone());
});

test("the input is overwritten only on request", posix, () => {
  const page = write(".html", PAGE), chrome = browser(rendered("<p>x</p>"));
  const link = path(".html");
  symlinkSync(page, link);
  for (const args of [[page], [page, "--out", page], [page, "--out", link], [page, "--in-place", "--out", path(".html")]]) {
    const r = run(...args, "--chrome", chrome);
    assert.equal(r.status, 2, args.join(" "));
    assert.equal(readFileSync(page, "utf8"), PAGE);
  }
  assert.equal(run(page, "--in-place", "--chrome", chrome).status, 0);
  assert.match(readFileSync(page, "utf8"), /data-perry-prerendered><p>x<\/p><\/div>/);
  const again = run(page, "--in-place", "--chrome", chrome);
  assert.equal(again.status, 1);
  assert.match(again.stderr, /already prerendered/);
});

test("misuse is an error before the browser starts", () => {
  const page = write(".html", PAGE);
  for (const args of [
    [], [page, "--out"], [page, "--out", "--url"], [page, "--in-place", "--url"], [page, "--in-place", "--chrome"],
    [page, "--in-place", "--what"], [page, page, "--in-place"], [page, "--out", "a", "--out", "b"],
    [page, "--in-place", "--timeout", "0"], [page, "--in-place", "--timeout", "soon"], [page, "--in-place", "--timeout", "Infinity"],
  ]) {
    const r = run(...args);
    assert.equal(r.status, 2, args.join(" ") + r.stderr);
    assert.match(r.stderr, /usage: perry-web-prerender/);
  }
  assert.equal(readFileSync(page, "utf8"), PAGE);
  assert.equal(run("--help").status, 0);
});

test("a failed or empty render writes nothing", posix, () => {
  for (const chrome of [browser(rendered("  ")), browser("<html></html>"), browser("", "process.exit(3)"), path("-missing")]) {
    const out = path(".html");
    assert.equal(run(write(".html", PAGE), "--out", out, "--chrome", chrome).status, 1);
    assert.ok(!existsSync(out));
  }
});

// npm links the command into a bin directory and publishes only what `files` lists.
test("the npm package installs the command", posix, () => {
  const manifest = JSON.parse(readFileSync(new URL("../package.json.tmpl", import.meta.url), "utf8"));
  assert.equal(manifest.bin["perry-web-prerender"], "bin/web-prerender.mjs");
  assert.ok(manifest.files.includes("bin/"));
  const link = path("-perry-web-prerender");
  symlinkSync(SCRIPT, link);
  const r = spawnSync(process.execPath, [link, "--help"], { encoding: "utf8" });
  assert.match(r.stdout, /usage: perry-web-prerender/);
});
