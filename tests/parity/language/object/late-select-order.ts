// R-WORD-UNSTABLE: every fill order of a literal's late keys, read and
// stored at sites shared with other literals (two receivers, then three).
function get2(o: any) { return o.v; }
function get3(o: any) { return o.v; }
function put2(o: any, x: number) { o.v = x; }
function bump3(o: any) { o.v += 1; return o.v; }
function late(): any { return { a: 1, v: 10 }; }
function fillP(o: any, x: number) { o.p = x; }
function fillQ(o: any, x: number) { o.q = x; }
function fillR(o: any, x: number) { o.r = x; }
const plain: any = { v: 20 };
const wide: any = { a: 1, b: 2, c: 3, v: 30 };

const fills = [fillP, fillQ, fillR];
const orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0], [1], [2], [2, 1], [0, 2]];
const out: string[] = [];
let sum = 0;
for (const order of orders) {
  const o = late();
  let n = 0;
  for (const k of order) {
    fills[k](o, 100 + k);
    n += get2(o) + get2(plain);
    put2(o, get2(o) + 1);
    n += get3(o) + get3(plain) + get3(wide);
    n += bump3(o) + bump3(plain) + bump3(wide);
  }
  sum += n;
  out.push(Object.keys(o).join("") + ":" + o.v + ":" + o.a + ":" + [o.p, o.q, o.r].join("/") + ":" + JSON.stringify(o));
}
console.log(out.join("\n"));
console.log(sum, plain.v, wide.v, JSON.stringify(plain), JSON.stringify(wide));
