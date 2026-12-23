// A function that is inlined into a callback without a name keeps its frame
// in `err.stack`: the callback has nothing to print, its caller does.
const frames = (e: any): string => String(e.stack).split("\n").slice(1)
  .map((l) => /^\s+at (?:async )?(?:new )?([\w.]+)/.exec(l.replace(/\(.*|file:.*/, ""))?.[1] ?? "")
  .filter((n) => /^(Box\.)?(read|bump)$/.test(n)).map((n) => n.replace("Box.", "")).join(" ");
const show = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e) { console.log(n, (e as Error).name, frames(e)); } };
class Box {
  v: any;
  constructor(v: any) { this.v = v; }
  read(): any { return this.v.x.y; }
  bump(k: number): number { return this.v.x.y + k; }
}
const deep = (n: number, f: () => any): any => n === 0 ? f() : [deep(n - 1, f)][0];
const good = new Box({ x: { y: 3 } }), bad = new Box(null);
show("works", () => [good.read(), good.bump(4), [1, 2].map((v) => good.bump(v))].join());
show("a value lives over the call", () => { const o = { z: 1 }; const r = bad.read(); return [o, r]; });
show("in a loop", () => { const o = [1, 2].map((v) => v + 1); for (let i = 0; i < 3; i++) o.push(bad.bump(i)); return o; });
show("after one that works", () => { const o: any[] = []; for (const b of [good, bad]) o.push(b.read()); return o; });
show("in a nested callback", () => [good, bad].map((b) => { const o: any[] = [1]; o.push(b.read()); return o; }));
// The callback takes no place of its own at the limit.
const old = Error.stackTraceLimit;
for (const limit of [1, 2, 3, 5]) {
  Error.stackTraceLimit = limit;
  try { deep(9, () => { const o: any[] = []; for (const b of [good, bad]) o.push(b.read()); return o; }); }
  catch (e) { const n = frames(e).split(" "); console.log("limit", limit, n[0], n.length <= limit); }
}
Error.stackTraceLimit = old;
export {};
