// A regular expression literal in a loop inside a worker: every evaluation is
// a new object with its own lastIndex and properties, whichever agent runs it.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

function facts(tag: string): string[] {
  const out: string[] = [];
  const made: RegExp[] = [];
  let garbage: unknown[] = [];
  for (let i = 0; i < 4000; i++) {
    const re = /(\d+)-(?<tail>[a-z]+)/gu;
    if (i < 3) made.push(re);
    const m = re.exec(`x${i}-${tag} 7-z`)!;
    if (m[1] !== String(i) || m.groups!.tail !== tag || re.lastIndex !== `x${i}-${tag}`.length) {
      out.push("wrong at " + i);
      break;
    }
    if (/^A+$/i.test("aAa") !== true || /^A+$/.test("aAa") !== false) out.push("flags at " + i);
    garbage.push({ i, s: "g".repeat(i % 97) });
    if (garbage.length > 500) garbage = [];
  }
  out.push(String(made[0] !== made[1]), String(made[0].lastIndex), made[2].source, made[2].flags);
  const each = (n: number) => {
    const re: any = /same/g;
    const before = [re.lastIndex, re.mark, re.source, re.flags].join();
    re.lastIndex = n;
    re.mark = n;
    if (n === 1) re.compile("other", "i");
    return before;
  };
  out.push(each(1), each(2), each(3));
  out.push([/a/, /a/].map((r) => r.source).join(), String(/é–\/[/]/.test("é–//")), /(?:)/.source);
  return out;
}

if (isMainThread) {
  console.log("main", facts("main").join(" | "));
  const start = (name: string) =>
    new Promise<string>((resolve, reject) => {
      const w = new Worker(new URL(import.meta.url), { workerData: name });
      w.on("message", resolve);
      w.on("error", reject);
    });
  const both = await Promise.all([start("one"), start("two")]);
  console.log(both.join("\n"));
  console.log(await start("three"));
  console.log("main", facts("again").join(" | "));
} else {
  parentPort!.postMessage(workerData + " " + facts(workerData).join(" | "));
}
