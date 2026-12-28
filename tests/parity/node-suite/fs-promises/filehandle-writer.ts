// parity-node-argv: --experimental-stream-iter
// A writer reports each failed write and counts the bytes of strings and buffers alike.
import * as fsp from "node:fs/promises";
import * as fs from "node:fs";
import { tmpdir } from "node:os";
const P = `${tmpdir()}/perry-filehandle-writer.txt`;
const code = (e: any) => (e?.code ? e.name + " " + e.code + " " + e.message : String(e));
const t = async (n: string, f: () => any) => {
  try {
    console.log(n, await f());
  } catch (e) {
    console.log(n, "THROW", code(e));
  }
};
const cat = () => fs.readFileSync(P, "utf8");
const b = (s: string) => new TextEncoder().encode(s);
let h: any = await fsp.open(P, "w");
let w = h.writer();
console.log(
  Object.getOwnPropertyNames(w).sort().join(),
  Object.getOwnPropertySymbols(w).map(String).sort().join(),
);
await t("write", () => w.write(b("abc")));
await t("writestr", () => w.write("def"));
await t("writev", () => w.writev([b("1"), "23", b("")]));
await t("writeSync", () => w.writeSync(b("S")));
await t("writevSync", () => w.writevSync([b("V"), "W"]));
await t("sig", () => w.write(b("no"), { signal: AbortSignal.abort() }));
await t("badsig", () => w.write(b("no"), { signal: 3 }));
await t("num", () => w.write(5));
await t("numv", () => w.writev(5));
await t("numv2", () => w.writev([5]));
await t("second writer", () => h.writer());
await t("end", () => w.end());
await t("end again", () => w.end());
await t("write after end", () => w.write(b("x")));
await t("ws after end", () => w.writeSync(b("x")));
await t("wvs after end", () => w.writevSync([b("x")]));
await t("endSync after", () => w.endSync());
await t("fail after end", () => w.fail(new Error("f")));
await t("file", cat);
await t("reuse", () => {
  const w2 = h.writer();
  return w2.writeSync(b("again")) + " " + w2.endSync();
});
await h.close();
await t("closed", () => h.writer());
await t("file", cat);
// errors: read-only fd
h = await fsp.open(P, "r");
w = h.writer();
await t("ro write", () => w.write(b("abc")));
await t("ro after", () => w.write(b("abc")));
await t("ro end", () => w.end());
await h.close();
h = await fsp.open(P, "r");
w = h.writer();
await t("ro writev", () => w.writev([b("abc"), b("d")]));
await t("ro writeSync", () => w.writeSync(b("abc")));
await t("ro writevSync", () => w.writevSync([b("abc")]));
await t("ro endSync", () => w.endSync());
await h.close();
h = await fsp.open(P, "r");
w = h.writer();
await t("ro2 writeSync", () => w.writeSync(b("abc")));
await t("ro2 writevSync", () => w.writevSync([b("abc")]));
await t("end", () => w.end());
await h.close();
// fail
h = await fsp.open(P, "w");
w = h.writer();
await t("wr", () => w.write(b("zz")));
await t("fail", () => w.fail(new Error("why")));
await t("write", () => w.write(b("x")));
await t("writev", () => w.writev([b("x")]));
await t("sync", () => w.writeSync(b("x")));
await t("end", () => w.end());
await t("endSync", () => w.endSync());
await h.close();
h = await fsp.open(P, "w");
w = h.writer();
await t("fail()", () => w.fail());
await t("write", () => w.write(b("x")));
await h.close();
// limit
h = await fsp.open(P, "w");
w = h.writer({ limit: 5 });
await t("l1", () => w.write(b("abc")));
await t("l2", () => w.write(b("def")));
await t("l2s", () => w.writeSync(b("def")));
await t("l3", () => w.write(b("de")));
await t("lv", () => w.writev([b("d")]));
await t("lvs", () => w.writevSync([b("d")]));
await t("end", () => w.end());
await t("file", cat);
await h.close();
for (const o of [
  { limit: -1 },
  { limit: "x" },
  { start: -1 },
  { start: "a" },
  { autoClose: 1 },
  { chunkSize: 0 },
  { chunkSize: "a" },
]) {
  h = await fsp.open(P, "w");
  await t("opt " + JSON.stringify(o), () => {
    const x = h.writer(o);
    x.endSync();
    return typeof x;
  });
  await h.close();
}
// start, autoClose
fs.writeFileSync(P, "0123456789");
h = await fsp.open(P, "r+");
w = h.writer({ start: 3, autoClose: true });
await t("s", () => w.write(b("AB")));
await t("s2", () => w.writev([b("C"), b("D")]));
await t("s3", () => w.writeSync(b("E")));
await t("end", () => w.end());
await t("fd", () => h.fd);
await t("file", cat);
h = await fsp.open(P, "w");
w = h.writer({ autoClose: true });
w.writeSync(b("ab"));
await t("endSync", () => w.endSync());
await t("fd", () => h.fd);
h = await fsp.open(P, "w");
w = h.writer({ autoClose: true });
await t("fail ac", () => w.fail(new Error("x")));
await new Promise((o) => setTimeout(o, 20));
await t("fd", () => h.fd);
// concurrency
h = await fsp.open(P, "w");
w = h.writer();
const ps = [w.write(b("a".repeat(10))), w.write(b("b".repeat(10))), w.writev([b("c"), b("d")])];
await t("ps", async () =>
  (await Promise.allSettled(ps)).map((x: any) => x.status + (x.reason ? code(x.reason) : "")),
);
await t("end", () => w.end());
await t("file", cat);
await h.close();
h = await fsp.open(P, "w");
w = h.writer();
const p1 = w.write(b("a".repeat(10)));
const pe = w.end();
await t("p1", () => p1);
await t("pe", () => pe);
await t("file", cat);
await h.close();
{
  h = await fsp.open(P, "w");
  {
    await using ww = h.writer();
    await ww.write(b("disp"));
  }
  await t("d", () => h.writer().endSync());
  await h.close();
  await t("file", cat);
}
h = await fsp.open(P, "w");
w = h.writer();
await t("asyncdispose", () => w[Symbol.asyncDispose]());
await t("w", () => w.write(b("1")));
await h.close();
await t("big", async () => {
  h = await fsp.open(P, "w");
  w = h.writer();
  for (let i = 0; i < 100; i++) await w.write(new Uint8Array(70000));
  const r = await w.end();
  await h.close();
  return r + " " + fs.statSync(P).size;
});
