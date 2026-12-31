// parity-gc: verify
// perry-test: run-timeout=120
// Ids of the shared handle band: a payload whose id JS still holds, in whatever place, is never
// handed to a new object. The band has 262 k ids, so 300 k decoders reuse the freed ones.
import { StringDecoder } from "node:string_decoder";
import { createECDH } from "node:crypto";
import * as http from "node:http";
const N = 300_000;
const half = Buffer.from([0xe2, 0x82]), rest = Buffer.from([0xac]);
function decoder(tag: string): any { const d: any = new StringDecoder("utf8"); d.write(half); d.tag = tag; return d; }
class Box { v: any; constructor(v: any) { this.v = v; } }
async function main() {
  const inArray: any[] = [], inMap = new Map<string, any>(), inBox: Box[] = [], inClosure: (() => any)[] = [];
  for (let i = 0; i < 40; i++) {
    inArray.push(decoder("a" + i)); inMap.set("m" + i, decoder("m" + i)); inBox.push(new Box(decoder("b" + i)));
    const d = decoder("c" + i); inClosure.push(() => d);
  }
  const weak = new WeakMap<any, number>(); inArray.forEach((d, i) => weak.set(d, i));
  // Closed and finished: their ids are retired while JS holds the objects.
  const closed: any[] = [];
  for (let i = 0; i < 5; i++) {
    const s: any = http.createServer((q, r) => { r.end("x" + i); }); s.tag = "s" + i;
    await new Promise<void>((ok) => s.listen(0, "127.0.0.1", () => ok()));
    const body = await new Promise<string>((ok) => {
      const q: any = http.get({ port: s.address().port, host: "127.0.0.1", agent: false }, (r: any) => {
        let t = ""; r.on("data", (c: any) => { t += c; }); r.on("end", () => ok(t)); r.tag = "r" + i; closed.push(r);
      });
      q.tag = "q" + i; closed.push(q);
    });
    await new Promise<void>((ok) => s.close(() => ok()));
    closed.push(s); if (body !== "x" + i) console.log("body", body);
  }
  const tags = closed.map((c) => c.tag).join();
  const onlyLocal = decoder("local"); const dh: any = createECDH("prime256v1"); const pub = dh.generateKeys("hex");
  let clash = 0, wrong = 0;
  for (let i = 0; i < N; i++) {
    const f: any = new StringDecoder("utf8");
    if (f.tag !== undefined) clash++;
    if (f.write(rest) === "\u20ac") wrong++;
  }
  console.log("fresh", clash, wrong);
  const good = (d: any, tag: string) => d.tag === tag && d.write(rest) === "\u20ac" && d.write(half) === "";
  console.log("array", inArray.filter((d, i) => good(d, "a" + i) && weak.get(d) === i).length);
  console.log("map", [...inMap].filter(([k, d]) => good(d, k)).length);
  console.log("box", inBox.filter((b, i) => good(b.v, "b" + i)).length);
  console.log("closure", inClosure.filter((f, i) => good(f(), "c" + i)).length);
  console.log("local", good(onlyLocal, "local"), dh.getPublicKey("hex") === pub);
  console.log("closed", closed.map((c) => c.tag).join() === tags, closed.filter((c) => c.listening).length, closed.filter((c) => c.statusCode === 200).length);
}
main().then(() => process.exit(0));
