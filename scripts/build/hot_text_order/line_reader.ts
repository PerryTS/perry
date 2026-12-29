// A line-buffered reader that mostly waits: it consumes standard input line
// by line through readline's line events, keeps running counters and a
// heartbeat, flushes a summary on a quiet period and on exit.
import { createInterface } from "node:readline";

const counts = new Map<string, number>();
let total = 0;
let longest = "";
let lastActivity = Date.now();

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
let reported = false;
const heartbeat = setInterval(() => {
  if (!reported && Date.now() - lastActivity > 1000) { reported = true; flush("idle"); }
}, 100);

function flush(why: string): void {
  const top = [...counts.entries()].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).slice(0, 3);
  process.stderr.write(`[${why}] ${total} lines, top ${top.map(([w, c]) => `${w}:${c}`).join(" ")}\n`);
}

rl.on("line", (line: string) => {
  lastActivity = Date.now();
  reported = false;
  total++;
  if (line.length > longest.length) longest = line;
  for (const word of line.toLowerCase().split(/[^a-z0-9]+/)) {
    if (word) counts.set(word, (counts.get(word) ?? 0) + 1);
  }
});
rl.on("close", () => {
  clearInterval(heartbeat);
  flush("end");
  console.log(`lines ${total} longest ${longest.length} words ${counts.size}`);
});
