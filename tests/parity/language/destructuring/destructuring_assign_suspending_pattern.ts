// A destructuring assignment whose value is used and whose pattern holds an
// `await` or `yield` stores every target, in source order, and evaluates its
// right-hand side and each computed key once.

const log: string[] = [];
function src(v: any): any {
  log.push("src");
  return v;
}
function key(k: string): string {
  log.push("key " + k);
  return k;
}

async function objects(): Promise<void> {
  const o: any = {};
  let a: any, b: any, r: any;
  const v = ({ a, [key("x")]: b = await "dflt", m: o[await "p"], ...r } = src({ a: 1, m: 2, z: 3 }));
  console.log("object:", a, b, JSON.stringify(o), JSON.stringify(r), v.z, log.join(","));
  log.length = 0;

  let s: any, t: any;
  const w = ({ s = await 7, t } = src({ t: 8 }));
  console.log("shorthand default:", s, t, JSON.stringify(w), log.join(","));
  log.length = 0;
}

async function arrays(): Promise<void> {
  const o: any = {};
  let p: any, d: any, q: any;
  const w = ([p, o[await "i"], d = await 5, ...q] = src([1, 2, undefined, 4, 5]));
  console.log("array:", p, JSON.stringify(o), d, JSON.stringify(q), w.length, log.join(","));
  log.length = 0;

  let x: any, y: any;
  const u = ([[x], { y }] = [[await 1], { y: await 2 }]);
  console.log("nested:", x, y, JSON.stringify(u));
}

function* gen(): any {
  const t: any = {};
  let a: any, r: any;
  const v = ({ a, k: t[yield "first"], ...r } = { a: 1, k: 2, j: 3 });
  console.log("generator:", a, JSON.stringify(t), JSON.stringify(r), v.j);
  let e: any;
  const w = ([e = yield "second"] = []);
  console.log("generator default:", e, w.length);
}

let C: any;
let D: any;
const cast = ([C as any, D!] = [1, 2]);
console.log("cast targets:", C, D, cast.length);

async function main(): Promise<void> {
  await objects();
  await arrays();
  const it = gen();
  console.log(it.next().value);
  console.log(it.next("p").value);
  console.log(it.next("dv").done);
}
main();
