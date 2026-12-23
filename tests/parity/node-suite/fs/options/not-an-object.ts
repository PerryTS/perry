// What fs calls do with options that are a function, a class, a proxy of one,
// or an object whose option has the wrong type. node's `getOptions` calls treat
// a function as no options; `mkdir` and the `stat` family read its properties;
// `rm`, `cp` and the promise form of `stat` reject it, and an array.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fs-options-"));
const file = path.join(dir, "a.txt");
fs.mkdirSync(path.join(dir, "sub"));
fs.writeFileSync(path.join(dir, "sub", "b.txt"), "b");
let count = 0;
const fresh = () => path.join(dir, "n" + count++);
const captured = { c: 1 };
const kinds: [string, () => any][] = [
  ["object", () => ({})],
  ["null prototype", () => Object.create(null)],
  ["instance", () => new (class { own = 1; })()],
  ["inherits", () => Object.create({ unused: 1 })],
  ["arrow", () => () => 1],
  ["function", () => function () {}],
  ["with captures", () => () => [captured, dir, count]],
  ["class", () => class {}],
  ["bound", () => (() => 1).bind(null)],
  ["array", () => []],
  ["map", () => new Map()],
  ["proxy", () => new Proxy({}, {})],
  ["proxy of function", () => new Proxy(() => 1, {})],
];
const wrote = (write: (p: string) => void) => {
  const p = fresh();
  fs.writeFileSync(p, "1");
  write(p);
  return fs.readFileSync(p, "utf8");
};
const uses: [string, string, any, (o: any) => any][] = [
  ["readFileSync", "encoding", "utf8", (o) => typeof fs.readFileSync(file, o)],
  ["writeFileSync", "flag", "a", (o) => wrote((p) => fs.writeFileSync(p, "2", o))],
  ["writeFileSync mode", "mode", 0o600, (o) => { const p = fresh(); fs.writeFileSync(p, "1", o); return (fs.statSync(p).mode & 0o777).toString(8); }],
  ["writeFileSync encoding", "encoding", "hex", (o) => wrote((p) => fs.writeFileSync(p, "6162", o))],
  ["appendFileSync", "encoding", "hex", (o) => typeof wrote((p) => fs.appendFileSync(p, "6162", o))],
  ["readdirSync types", "withFileTypes", true, (o) => typeof fs.readdirSync(path.join(dir, "sub"), o)[0]],
  ["readdirSync recursive", "recursive", true, (o) => fs.readdirSync(dir, o).some((e: any) => String(e).endsWith("b.txt"))],
  ["readdirSync encoding", "encoding", "buffer", (o) => Buffer.isBuffer(fs.readdirSync(path.join(dir, "sub"), o)[0])],
  ["mkdirSync", "recursive", true, (o) => { const p = path.join(fresh(), "x", "y"); fs.mkdirSync(p, o); return fs.existsSync(p); }],
  ["statSync bigint", "bigint", true, (o) => typeof fs.statSync(file, o).size],
  ["statSync missing", "throwIfNoEntry", false, (o) => fs.statSync(path.join(dir, "missing"), o)],
  ["lstatSync bigint", "bigint", true, (o) => typeof fs.lstatSync(file, o).size],
  ["rmSync", "force", true, (o) => String(fs.rmSync(fresh(), o))],
  ["cpSync", "recursive", true, (o) => { const p = fresh(); fs.cpSync(path.join(dir, "sub"), p, o); return fs.readdirSync(p); }],
  ["mkdtempSync", "encoding", "buffer", (o) => Buffer.isBuffer(fs.mkdtempSync(path.join(dir, "t-"), o))],
  ["realpathSync", "encoding", "buffer", (o) => Buffer.isBuffer(fs.realpathSync(dir, o))],
];
const attempt = (what: string, f: () => any) => {
  let result: string;
  try { result = String(f()); } catch (e: any) { result = "throws " + e.name + " " + e.code; }
  console.log(what + " | " + result);
};
fs.writeFileSync(file, "hello");
for (const [kind, make] of kinds) {
  for (const [name, key, value, use] of uses) {
    attempt(`${kind}, ${name}, none`, () => use(make()));
    for (const [before, after] of [[0, 0], [1, 0], [0, 1], [2, 0], [4, 3]]) {
      const options = make();
      for (let i = 0; i < before; i++) options["p" + i] = i;
      options[key] = value;
      for (let i = 0; i < after; i++) options["q" + i] = "q" + i;
      attempt(`${kind}, ${name}, ${before} before, ${after} after`, () => use(options));
    }
  }
  // An accessor runs once, on the options themselves.
  let reads = 0;
  const options = make();
  Object.defineProperty(options, "bigint", { get() { reads++; return this === options; }, configurable: true });
  attempt(`${kind}, getter`, () => typeof fs.statSync(file, options).size + " " + reads);
}

// A flag that is neither a string nor an integer.
for (const flag of [0.5, NaN, Infinity, 1e300, true, {}, [], () => 1, Symbol("s"), 5n, null, undefined, "", 0, false]) {
  attempt(`flag ${String(flag)}, write`, () => wrote((p) => fs.writeFileSync(p, "2", { flag } as any)));
  if (flag !== false && flag !== "") attempt(`flag ${String(flag)}, read`, () => fs.readFileSync(file, { flag, encoding: "utf8" } as any));
  attempt(`flag ${String(flag)}, append`, () => wrote((p) => fs.appendFileSync(p, "2", { flag } as any)));
}

const settle = async (what: string, f: () => Promise<any>) => {
  try { console.log(what + " | " + String(await f())); } catch (e: any) { console.log(what + " | rejects " + e.name + " " + e.code); }
};
const main = async () => {
  for (const [kind, make] of kinds) {
    const p = fresh();
    fs.writeFileSync(p, "1");
    await settle(`${kind}, promises.writeFile`, async () => { await fs.promises.writeFile(p, "2", Object.assign(make(), { flag: "a" })); return fs.readFileSync(p, "utf8"); });
    await settle(`${kind}, promises.readFile`, async () => typeof (await fs.promises.readFile(p, Object.assign(make(), { encoding: "utf8" }))));
    await settle(`${kind}, promises.stat`, async () => typeof (await fs.promises.stat(p, Object.assign(make(), { bigint: true }))).size);
    await settle(`${kind}, promises.lstat`, async () => typeof (await fs.promises.lstat(p, make())).size);
    await settle(`${kind}, readFile`, () => new Promise((resolve, reject) => {
      const options = Object.assign(make(), { encoding: "utf8" });
      if (typeof options === "function") resolve("the options are the callback");
      else fs.readFile(p, options, (e, data) => (e ? reject(e) : resolve(typeof data)));
    }));
    await settle(`${kind}, createReadStream`, () => new Promise((resolve, reject) => {
      let text = "";
      fs.createReadStream(file, Object.assign(make(), { start: 1, end: 2, encoding: "utf8" })).on("data", (d) => (text += typeof d + d)).on("end", () => resolve(text)).on("error", reject);
    }));
  }
  fs.rmSync(dir, { recursive: true, force: true });
};
main();
