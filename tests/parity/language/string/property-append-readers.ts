// Readers between two appends to a long text, and the ways such a text leaves:
// as a key, in JSON, through a Map, to a file and to a worker.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

function grown(tail: string) {
  const o = { s: "g".repeat(300) };
  for (let i = 0; i < 9; i++) o.s += "-" + i;
  o.s += tail;
  return o;
}

if (!isMainThread) {
  parentPort!.postMessage([workerData.s.length, workerData.s.slice(-6), workerData.s]);
} else {
  const o = { s: "" };
  const other = { s: "" };
  let n = 0;
  for (let i = 0; i < 300; i++) {
    o.s += "piece" + i + ",";
    other.s += "piece" + i + ",";
    n += o.s.length + o.s.charCodeAt(o.s.length - 2) + o.s.indexOf("piece" + i) + o.s.lastIndexOf(",");
    n += o.s.slice(-4).length + o.s.substring(3, 9).length + (o.s[o.s.length - 1] === "," ? 1 : 0);
    n += (o.s === other.s ? 1 : 0) + (o.s < other.s + "a" ? 1 : 0) + (o.s.endsWith(i + ",") ? 1 : 0);
    n += (o.s.includes("," + i) ? 1 : 0) + (o.s.at(-1) === "," ? 1 : 0) + o.s.codePointAt(0)!;
    n += o.s.trimEnd().length + o.s.split(",").length + o.s.toUpperCase().length + o.s.replace("piece0", "").length;
  }
  console.log(n, o.s.length, typeof o.s, `${o.s}`.length, [...o.s].length);

  const a = grown("key"), b = grown("key");
  const record: any = { [a.s]: 1 };
  record[b.s] += 1;
  a.s += "!";
  console.log(record[b.s], a.s in record, Object.keys(record)[0].slice(-5));
  const map = new Map<string, number>([[b.s, 7]]), set = new Set([b.s]);
  console.log(map.get(grown("key").s), set.has(grown("key").s), map.has(a.s));
  // Two long keys with one text, each a fresh result of `+`.
  const stem = "k".repeat(255) + b.s.length, keyed: any = { [stem]: 0 };
  keyed[stem + "p"] = 1;
  keyed[stem + "p"] += 1;
  console.log(Object.keys(keyed).length, keyed[stem + "p"], stem + "p" in keyed, JSON.parse(JSON.stringify(keyed))[stem + "p"]);
  switch (b.s) { case grown("key").s: console.log("same case"); break; default: console.log("other case"); }

  const json = JSON.stringify({ text: grown('"\n').s, list: [grown("é").s] });
  console.log(json.length, JSON.parse(json).text === grown('"\n').s, JSON.parse(json).list[0].slice(-3));
  console.log(structuredClone(b).s === b.s, Buffer.from(b.s).toString("utf8") === b.s, encodeURIComponent(b.s).length);

  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "append-")), "out.txt");
  fs.writeFileSync(file, b.s);
  b.s += "more";
  fs.appendFileSync(file, b.s);
  console.log(fs.readFileSync(file, "utf8") === grown("key").s + b.s);
  fs.rmSync(path.dirname(file), { recursive: true });

  const locked = Object.freeze(grown("locked"));
  try { (locked as any).s += "x"; } catch (e: any) { console.log(e.name, locked.s.slice(-6)); }
  const log: string[] = [];
  const watched: any = new Proxy(grown("p"), {
    get(t: any, k) { log.push("get " + String(k)); return t[k]; },
    set(t: any, k, v) { log.push("set " + String(k)); t[k] = v; return true; },
  });
  watched.s += "q"; watched.s += "r";
  let inner = grown("a").s;
  const accessor = { get s() { log.push("read"); return inner; }, set s(v) { log.push("write"); inner = v; } };
  accessor.s += "b"; accessor.s += "c";
  console.log(log.join(), watched.s.slice(-3), inner.slice(-3));

  const sent = grown("sent");
  const worker = new Worker(new URL(import.meta.url), { workerData: sent });
  sent.s += "later";
  worker.on("message", (m) => { console.log(m[0], m[1], m[2] === grown("sent").s, sent.s.slice(-5)); });
}
