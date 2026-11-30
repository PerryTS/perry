#!/usr/bin/env node
// Snapshots a `perry --target web` page into static HTML.
//
// The emitted page has an empty `<div id="perry-root"></div>` and builds every element after
// the WASM boots. This renders the page in headless Chrome and writes the rendered root into
// a copy of the HTML, marked `data-perry-prerendered`; at boot the page's runtime swaps the
// live UI in for it. See "Prerendering" in docs/src/platforms/wasm.md.
import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { spawn, spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const USAGE = "usage: perry-web-prerender <page.html> (--out <file> | --in-place) [--url <url>] [--chrome <exe>] [--timeout <seconds>]";
const EMPTY_ROOT = '<div id="perry-root"></div>';

function fail(message, code = 1) {
  console.error("perry-web-prerender: " + message);
  process.exit(code);
}

function parseArgs(argv) {
  const options = { "--out": undefined, "--url": undefined, "--chrome": undefined, "--timeout": undefined };
  const pages = [];
  let inPlace = false;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (Object.hasOwn(options, arg)) {
      const value = argv[++i];
      if (value === undefined || value === "" || value.startsWith("--")) fail(arg + " needs a value\n" + USAGE, 2);
      if (options[arg] !== undefined) fail(arg + " is given twice\n" + USAGE, 2);
      options[arg] = value;
    } else if (arg === "--in-place") inPlace = true;
    else if (arg.startsWith("-")) fail("unknown option " + arg + "\n" + USAGE, 2);
    else pages.push(arg);
  }
  if (pages.length !== 1) fail("expected one page\n" + USAGE, 2);
  if (inPlace === (options["--out"] !== undefined)) fail("give either --out <file> or --in-place\n" + USAGE, 2);
  const timeout = Number(options["--timeout"] ?? 60);
  // setTimeout fires at once for a delay above 2^31-1 ms.
  if (!(timeout > 0 && timeout <= 86400)) fail("--timeout must be between 0 and 86400 seconds\n" + USAGE, 2);
  const page = resolve(pages[0]);
  if (!existsSync(page)) fail("no such file: " + page);
  const out = inPlace ? page : resolve(options["--out"]);
  if (!inPlace && existsSync(out) && realpathSync(out) === realpathSync(page)) {
    fail("--out is the input page; pass --in-place to overwrite it", 2);
  }
  return { page, out, timeout, url: options["--url"] ?? pathToFileURL(page).href, chrome: options["--chrome"] };
}

function findChrome() {
  return [
    process.env.CHROME,
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser",
  ].find((p) => p && existsSync(p));
}

// `--virtual-time-budget` bounds only the page's own clock, so the wall clock is bounded
// here. The browser's helper processes inherit its stdout: the output goes to a file, and the
// whole process group is killed, so none of them can keep this process waiting.
function render(chrome, url, timeout) {
  const dir = mkdtempSync(join(tmpdir(), "perry-web-prerender-"));
  const dump = join(dir, "dom.html");
  const fd = openSync(dump, "w");
  return new Promise((done, reject) => {
    const child = spawn(chrome, [
      "--headless=new", "--disable-gpu", "--allow-file-access-from-files",
      "--virtual-time-budget=5000", "--dump-dom", url,
    ], { stdio: ["ignore", fd, "ignore"], detached: process.platform !== "win32" });
    const timer = setTimeout(() => {
      if (process.platform === "win32") spawnSync("taskkill", ["/pid", String(child.pid), "/T", "/F"]);
      else try { process.kill(-child.pid, "SIGKILL"); } catch { /* the group already ended */ }
      reject(new Error("the browser did not finish within " + timeout + " seconds"));
    }, timeout * 1000);
    child.on("error", (error) => { clearTimeout(timer); reject(error); });
    child.on("exit", (code, signal) => {
      clearTimeout(timer);
      if (code === 0) done(readFileSync(dump, "utf8"));
      else reject(new Error("the browser exited with " + (signal ?? code)));
    });
  }).finally(() => { closeSync(fd); rmSync(dir, { recursive: true, force: true }); });
}

// The root's opening tag and inner HTML in a serialized DOM. The serializer balances every
// <div> and escapes `<` in text, so the matching close is the one at depth 0 once comments,
// quoted attribute values and raw-text elements are skipped.
const TOKEN = /<!--[\s\S]*?-->|<(script|style|textarea|title|xmp|iframe|noembed|noframes|noscript)\b(?:"[^"]*"|'[^']*'|[^"'>])*>[\s\S]*?<\/\1\s*>|<(\/?)([a-z][^\s/>]*)((?:"[^"]*"|'[^']*'|[^"'>])*)>/gi;
export function findRoot(dom) {
  let depth = 0, tag, start;
  for (const token of dom.matchAll(TOKEN)) {
    if (token[3]?.toLowerCase() !== "div") continue;
    if (tag === undefined) {
      if (token[2] || !/\sid="perry-root"(?=\s|\/|$)/.test(token[4])) continue;
      tag = token[0]; start = token.index + tag.length; depth = 1;
    } else if ((depth += token[2] ? -1 : 1) === 0) {
      return { tag, inner: dom.slice(start, token.index) };
    }
  }
  return undefined;
}

// The page with its empty root replaced by the rendered one. The snapshot is spliced in as
// text: `String.replace` would expand `$&` and `$'` found in the page's content.
export function spliceSnapshot(html, root) {
  const at = html.indexOf(EMPTY_ROOT);
  if (at < 0) return undefined;
  const tag = root.tag.replace(/\sdata-perry-prerendered(="[^"]*")?/, "").slice(0, -1);
  return html.slice(0, at) + tag + " data-perry-prerendered>" + root.inner + "</div>" + html.slice(at + EMPTY_ROOT.length);
}

async function main(argv) {
  if (argv.includes("--help") || argv.includes("-h")) return console.log(USAGE);
  const { page, out, url, chrome = findChrome(), timeout } = parseArgs(argv);
  if (!chrome) fail("no Chrome found; pass --chrome <exe>");
  const html = readFileSync(page, "utf8");
  if (!html.includes(EMPTY_ROOT)) fail(page + " has no empty perry-root (already prerendered?)");
  const root = findRoot(await render(chrome, url, timeout));
  if (!root) fail("could not find the rendered perry-root in " + url);
  if (root.inner.trim() === "") fail("the page rendered an empty root; nothing to snapshot");
  writeFileSync(out, spliceSnapshot(html, root));
  console.log("perry-web-prerender: wrote " + out + " (" + Buffer.byteLength(root.inner) + " bytes of rendered root)");
}

// npm runs this through a symlink, so the script path is compared resolved.
if (process.argv[1] && realpathSync(process.argv[1]) === realpathSync(new URL(import.meta.url))) {
  main(process.argv.slice(2)).catch((error) => fail(error.message));
}
