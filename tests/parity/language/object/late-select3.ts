// R-WORD-UNSTABLE: a late-key literal filled out of order moves to its
// fill-last sibling layout (same slots, another key order). A read whose
// receivers are three literals holding the key at three slots selects the
// slot by class id; the late-key literal has none and is the default arm.
function site(o: any) { return o.pv; }
function setx(o: any, v: number) { o.x = v; }
function setz(o: any, v: number) { o.z = v; }
function make(): any { return { q1: 1, q2: 2, pv: "3" }; }
const w2: any = { q1: 1, pv: "2" };
const w4: any = { q1: 1, q2: 2, q3: 3, pv: "4" };
const a = make(), b = make();
setx(a, 1); setz(a, 2);
setz(b, 2); setx(b, 1);
console.log("" + site(w2) + site(a) + site(b) + site(w4), Object.keys(a).join(","), Object.keys(b).join(","));
let s = 0;
for (let i = 0; i < 100; i++) s += site(a).length + site(b).length + site(w2).length + site(w4).length + b.x + b.z;
console.log(s);
