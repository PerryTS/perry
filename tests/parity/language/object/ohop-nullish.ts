// A nullish receiver beside objects: the member read throws (same TypeError
// message as node) before the arguments run.
const log = [];
function k(t) { log.push(t); return "0"; }
function show(e) { console.log(e instanceof TypeError ? "TE " + e.message : "other " + e); }
const vals = [[1], null, { 0: 1 }, undefined];
for (let i = 0; i < 4; i++) {
  const o = vals[i];
  try { console.log(o.hasOwnProperty(k("v" + i))); } catch (e) { show(e); }
}
const arrs = [[1, 2], null];
for (const a of arrs) { try { console.log(a.hasOwnProperty(k("a"))); } catch (e) { show(e); } }
// Plain objects only, the nullish value from a read past the end.
function mk(i) { return { a: i, b: i + 1 }; }
const pool = [mk(0), mk(1), mk(2)];
for (let i = 0; i < 5; i++) {
  const o = pool[i];
  try { console.log(o.hasOwnProperty(k("p" + i)), o.hasOwnProperty("a")); } catch (e) { show(e); }
}
const np = [mk(3), null];
for (let i = 0; i < 2; i++) {
  try { console.log(np[i].hasOwnProperty(k("n" + i))); } catch (e) { show(e); }
}
console.log(log.join(","));
