// Readable.from hands out the chunk before the one it refuses.
import { Readable } from "node:stream";
const wait = (n: number) => new Promise<void>((r) => setTimeout(r, n));
const log: string[] = []; const L = (s: string) => log.push(s); const flush = (n: string) => console.log(n, "|", log.splice(0).join(" > "));
for (const [n, f] of Object.entries({ "from byte": () => Readable.from(["a", 5 as any, "b"], { objectMode: false }), "from byte async": () => Readable.from((async function* () { yield "a"; yield "b"; yield {}; yield "c"; })(), { objectMode: false }), "from null": () => Readable.from(["a", null as any, "b"]), "from byte buf": () => Readable.from([Buffer.from("z"), new Uint8Array([65]), true as any], { objectMode: false }) })) {
  const r = f(); r.on("data", (d) => L("data " + d)); r.on("end", () => L("end")); r.on("error", (e: any) => L("error " + e.code)); r.on("close", () => L("close")); await wait(15); flush(n);
  const r2 = f(); try { for await (const d of r2) L("it " + d); } catch (e: any) { L("caught " + e.code); } flush(n + " iterate");
}
