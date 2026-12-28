// push(), unshift() and setEncoding() refuse an encoding that nobody knows.
import { Readable, PassThrough, Writable } from "node:stream";
import { setImmediate as si } from "node:timers/promises";
const er = (e: any) => (e ? `${e.name}:${e.code}:${e.message}` : String(e));
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "THROWS", er(e)); } };
function gen(log: string[]) { let i = 0; return { [Symbol.asyncIterator]() { return this; }, async next() { return { value: "v" + i, done: i++ > 5 }; }, async return() { log.push("return"); return { done: true, value: undefined }; } }; }
(async () => {
  for (const objectMode of [false, true]) {
    const mk = (o: any = {}) => new Readable({ objectMode, read() {}, ...o });
    t("push enc " + objectMode, () => mk().push("ab", "nope" as any)); t("unshift enc " + objectMode, () => mk().unshift("ab", "nope" as any)); t("push hex " + objectMode, () => mk().push("6162", "hex"));
    t("push buf nope " + objectMode, () => mk().push(Buffer.from("a"), "nope" as any)); t("push empty nope " + objectMode, () => mk().push("", "nope" as any)); t("push enc same " + objectMode, () => mk({ encoding: "utf8" }).push("ab", "nope" as any)); t("unshift enc utf8 " + objectMode, () => mk({ encoding: "utf8" }).unshift("ab", "nope" as any)); t("push null nope " + objectMode, () => mk().push(null, "nope" as any));
    t("setEncoding " + objectMode, () => mk().setEncoding("nope" as any)); t("push '' enc '' " + objectMode, () => mk().push("ab", "" as any)); t("num enc " + objectMode, () => mk().push("ab", 5 as any));
  }
  for (const encoding of [undefined, null, "", 5] as any[]) t("setEncoding " + encoding, () => new Readable({ read() {} }).setEncoding(encoding).readableEncoding);
  t("constructor", () => new Readable({ encoding: "nope" as any }));
})();
