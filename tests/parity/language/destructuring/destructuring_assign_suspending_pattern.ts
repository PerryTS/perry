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

// `return()` or `throw()` at a `yield` of an array pattern closes the iterator
// once; a close that throws replaces a `return()` and does not close again.
function source(tag: string, value: any, close?: () => any): any {
  return {
    [Symbol.iterator]: () => ({
      next: () => ({ value, done: false }),
      return() {
        log.push("close " + tag);
        return close ? close() : {};
      },
    }),
  };
}
function* expression(s: any): any {
  const o: any = {};
  const r = ([o[yield 0]] = s);
  log.push("end " + (r === s));
}
function* statement(s: any): any {
  const o: any = {};
  try {
    [...o[yield 0]] = s;
  } finally {
    log.push("finally");
  }
}
function* declaration(s: any): any {
  const [a = yield 0] = s;
  log.push("end " + a);
}
function* caught(s: any): any {
  let a: any;
  try {
    const r = ([a = yield 0] = s);
  } catch (e: any) {
    log.push("caught " + e);
    return "from catch";
  }
}
function* nested(): any {
  let a: any, b: any;
  return ([[a = yield 0], b] = source("outer", source("inner", undefined)));
}
function complete(name: string, make: () => any, how: string): void {
  const it = make();
  it.next();
  let result: string;
  try {
    result = JSON.stringify(it[how]("Z"));
  } catch (e: any) {
    result = "threw " + (e.message ?? e);
  }
  console.log(name, how, result, log.join(","));
  log.length = 0;
}
function closing(): void {
  const fail = () => {
    throw new Error("close failed");
  };
  for (const how of ["return", "throw"]) {
    complete("expression", () => expression(source("s", 1)), how);
    complete("statement", () => statement(source("s", 1)), how);
    complete("declaration", () => declaration(source("s", undefined)), how);
    complete("nested", nested, how);
    complete("failing close", () => expression(source("s", 1, fail)), how);
  }
  complete("caught close", () => caught(source("s", undefined, fail)), "throw");
  complete("expression", () => expression(source("s", 1)), "next");
}

function* headers(): any {
  let x: any, y: any;
  let n = 0;
  while (([x = yield "while"] = [] as any) && n++ < 2) console.log("while:", x);
  for (; ({ x = yield "for" } = {} as any) && n < 5; [y = yield "update"] = []) {
    n++;
    console.log("for:", x, y);
  }
  do n++;
  while (({ ...{ n }, x: yield "do" }).x && n < 7);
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
  closing();
  const loop = headers();
  for (let step = loop.next(), k = 1; !step.done; k++) {
    console.log(step.value);
    step = loop.next(k);
  }
}
main();
