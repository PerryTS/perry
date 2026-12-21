// A delete of the last key of one of several literals a read site sees, then
// the key stored again: the runtime's delete compacts, the read stays right.
function site(o: Record<string, unknown>): unknown { return o.pv; }
const w2: Record<string, unknown> = { q1: 1, pv: "2" };
const w3: Record<string, unknown> = { q1: 1, q2: 2, pv: "3" };
const w4: Record<string, unknown> = { q1: 1, q2: 2, q3: 3, pv: "4" };
console.log("" + site(w2) + site(w3) + site(w4));
delete w3.pv;
console.log("" + site(w3));
w3.pv = "3b";
console.log("" + site(w2) + site(w3) + site(w4), Object.keys(w3).join(","));
