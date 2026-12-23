// R-DEL-HOLE + R-WORD-UNSTABLE: three literals read at one site; w3 has a
// late key, then loses a middle birth key and the read key, and gets them
// back.
function site(o: any) { return o.pv; }
function setz(o: any, v: number) { o.z = v; }
const w2: any = { q1: 1, pv: "2" };
const w3: any = { q1: 1, q2: 2, pv: "3" };
const w4: any = { q1: 1, q2: 2, q3: 3, pv: "4" };
setz(w3, 7);
console.log("" + site(w2) + site(w3) + site(w4));
delete w3.q1;
console.log("" + site(w2) + site(w3) + site(w4), Object.keys(w3).join(","), w3.q2, w3.z);
delete w3.pv;
console.log("" + site(w2) + site(w3) + site(w4), Object.keys(w3).join(","), w3.q2, w3.z);
w3.pv = "3b"; w3.q1 = 5;
console.log("" + site(w2) + site(w3) + site(w4), Object.keys(w3).join(","), w3.q1, w3.q2, w3.z, JSON.stringify(w3));
let s = 0; for (let i = 0; i < 100; i++) s += site(w3).length + site(w2).length + site(w4).length + w3.z + w3.q2;
console.log(s);
