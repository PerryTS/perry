// An interface held as any: its iteration, `this` in its listeners, the limit it
// takes and the wrappers of rawListeners().
import * as readline from "node:readline";
import { Readable, PassThrough } from "node:stream";
const er = (e: any) => `${e.name}:${e.code}:${e.message}`;
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "THROWS", er(e)); } };
function own(o: any) { const s = new Set<string>(); for (let p = o; p && p !== Object.prototype; p = Object.getPrototypeOf(p)) for (const k of Object.getOwnPropertyNames(p)) if (typeof o[k] === "function") s.add(k); return [...s].sort().join(); }
(async () => {
  { const rl: any = readline.createInterface({ input: Readable.from(["a\nb\n", "c"]) }); const got: string[] = []; for await (const l of rl) got.push(l); console.log("any", got.join()); }
  { const rl = readline.createInterface({ input: Readable.from(["a\nb\n", "c"]) }); const got: string[] = []; for await (const l of rl) got.push(l); console.log("typed", got.join()); }
  { const hold: any = { rl: readline.createInterface({ input: Readable.from(["a\nb\n", "c"]) }) }; const got: string[] = []; for await (const l of hold.rl) { got.push(l); break; } console.log("field", got.join()); t("iter", () => typeof hold.rl[Symbol.asyncIterator]); }
  {
    const input = new PassThrough(); const output = new PassThrough(); output.resume();
    const rl: any = readline.createInterface({ input, output });
    const seen: any[] = []; rl.on("line", function (this: any, l: string) { seen.push(l, this === rl); }); rl.once("line", function (this: any) { seen.push("once", this === rl); }); rl.on("close", function (this: any) { seen.push("close", this === rl); });
    t("raw", () => rl.rawListeners("line").map((f: any) => typeof f.listener).join()); t("listeners", () => rl.listeners("line").map((f: any) => typeof f.listener).join()); t("raw is", () => rl.rawListeners("line")[0] === rl.listeners("line")[0]); t("count", () => rl.listenerCount("line")); t("names", () => rl.eventNames().map(String).sort().join());
    for (const v of [-1, NaN, "3", undefined, null, 1.5, Infinity, 0]) t("setMax " + v, () => rl.setMaxListeners(v) === rl); t("getMax", () => rl.getMaxListeners()); rl.setMaxListeners(10);
    
    t("prompt", () => { rl.setPrompt("p> "); return rl.getPrompt(); });
    t("pause", () => rl.pause() === rl); t("resume", () => rl.resume() === rl); t("write", () => rl.write("typed\n")); t("prompt()", () => rl.prompt());
    input.write("one\ntwo\n"); await new Promise((r) => setTimeout(r, 20)); console.log(JSON.stringify(seen)); t("fire raw once", () => { rl.once("zz", (x: any) => console.log("zz", x)); const f = rl.rawListeners("zz")[0]; f("direct"); return rl.listenerCount("zz"); });
    const q = new Promise((r) => rl.question("q? ", r)); input.write("ans\n"); console.log("q", await q); t("removeAll", () => { rl.removeAllListeners("line"); return rl.listenerCount("line"); });
    rl.close(); await new Promise((r) => setTimeout(r, 10)); console.log(JSON.stringify(seen.slice(-2))); t("after close pause", () => rl.pause()); t("after close prompt", () => rl.prompt()); t("after close write", () => rl.write("x"));
  }
})();
