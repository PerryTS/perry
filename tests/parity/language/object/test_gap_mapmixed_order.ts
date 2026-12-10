// @ts-nocheck
// MAPMIXED: evaluation order at a mixed site: receiver first, then the arguments; a nullish receiver throws before them.
const log = [];
const m = new Map();
const lit = { get(k) { log.push("lit.get"); return 1; }, set(k, v) { log.push("lit.set"); return this; } };
const rs = [m, lit, undefined];
function recv(i) { log.push("recv" + i); return rs[i % 3]; }
function arg(n) { log.push("arg" + n); return n; }
for (let i = 0; i < 6; i++) {
  try {
    const r = recv(i).set(arg("k" + (i % 2)), arg(i));
    log.push(r === m ? "=m" : r === lit ? "=lit" : "=?");
    log.push("got:" + recv(i).get(arg("k" + ((i + 1) % 2))));
  } catch (e) {
    log.push(e instanceof TypeError ? "TypeError" : "other");
  }
}
console.log(log.join(" "));
const arr = [lit, m];
let j = 0;
const v = arr[j++].set("x", j++);
console.log(j, v === lit, String(arr[1].set("y", j) === m), m.get("y"));
