// parity-node-argv: --experimental-stream-iter
// pull() and pullSync() lock the handle, check their options and obey autoClose and signal.
import * as fsp from "node:fs/promises";
import * as fs from "node:fs";
import { tmpdir } from "node:os";
const P = `${tmpdir()}/perry-filehandle-pull.txt`;
const code = (e: any) => (e?.code ? e.name + " " + e.code + " " + e.message : String(e));
const t = async (n: string, f: () => any) => {
  try {
    console.log(n, await f());
  } catch (e) {
    console.log(n, "THROW", code(e));
  }
};
fs.writeFileSync(P, "0123456789");
const all = async (it: any) => {
  const o: string[] = [];
  for await (const x of it)
    o.push(Array.isArray(x) ? x.map((c: any) => new TextDecoder().decode(c)).join("|") : "?" + typeof x);
  return JSON.stringify(o);
};
const op = () => fsp.open(P, "r") as Promise<any>;
let h = await op();
console.log(
  typeof h.pull,
  typeof h.pullSync,
  typeof h.writer,
  h.pull?.length,
  h.pullSync?.length,
  h.writer?.length,
);
await t("all", () => all(h.pull()));
await t("locked?", () => all(h.pull()));
await h.close();
for (const o of [
  { start: 2 },
  { limit: 4 },
  { start: 2, limit: 3 },
  { chunkSize: 3 },
  { chunkSize: 3, limit: 7, start: 1 },
  { limit: 0 },
  { limit: -1 },
  { start: -1 },
  { chunkSize: 0 },
  { chunkSize: "a" },
  { autoClose: true },
  { start: 50 },
  { signal: AbortSignal.abort() },
]) {
  h = await op();
  await t("pull " + JSON.stringify(o), () => all(h.pull(o)));
  await t("fd", () => h.fd >= 0);
  await t("sync " + JSON.stringify(o), () => {
    const r: string[] = [];
    for (const x of h.pullSync(o)) r.push(x.map((c: any) => new TextDecoder().decode(c)).join("|"));
    return r.join(",");
  });
  await h.close().catch(() => {});
}
h = await op();
await t("break", async () => {
  for await (const x of h.pull({ chunkSize: 2, autoClose: true })) {
    break;
  }
  return h.fd;
});
await h.close();
await t("closed", () => h.pull());
