// Strict and loose equality over a value zoo, in unknown (parameter) and
// statically typed positions. Each row prints ===, !==, ==, != against every
// column as four strings of 0/1.

const LONG = "a heap string that is longer than any inline short string";
function buildLong(): string {
  let s = "";
  for (const part of LONG.split(" ")) s += (s.length ? " " : "") + part;
  return s;
}
const sym = Symbol("s");
const objA = { k: 1 };
const objB = { k: 1 };
function fn() {
  return 1;
}
function bigAtRunTime(n: number): bigint {
  return BigInt(n) * 1n;
}

const names = [
  "null", "undefined", "true", "false", "0", "-0", "NaN", "1", "1.5", "2**31",
  '""', '"a"', "long", "longCopy", "sym", "objA", "objB", "objA2", "fn", "1n", "bigRt",
];
const zoo: any[] = [
  null, undefined, true, false, 0, -0, NaN, 1, 1.5, 2 ** 31,
  "", "a", LONG, buildLong(), sym, objA, objB, objA, fn, 1n, bigAtRunTime(1),
];

function seq(a: any, b: any): boolean { return a === b; }
function sne(a: any, b: any): boolean { return a !== b; }
function leq(a: any, b: any): boolean { return a == b; }
function lne(a: any, b: any): boolean { return a != b; }

for (let i = 0; i < zoo.length; i++) {
  let s1 = "", s2 = "", s3 = "", s4 = "";
  for (let j = 0; j < zoo.length; j++) {
    s1 += seq(zoo[i], zoo[j]) ? "1" : "0";
    s2 += sne(zoo[i], zoo[j]) ? "1" : "0";
    s3 += leq(zoo[i], zoo[j]) ? "1" : "0";
    s4 += lne(zoo[i], zoo[j]) ? "1" : "0";
  }
  console.log(names[i].padEnd(10), s1, s2, s3, s4);
}

// Typed positions: a module-level null sentinel (Richards' NO_TASK), class
// fields, typed numbers, strings and bigints.
const NO_TASK = null;
const NO_WORK: undefined = undefined;
class Task {
  link: Task | null = null;
  work: object | undefined = undefined;
  flag: boolean = false;
}
const t1 = new Task();
const t2 = new Task();
t1.link = t2;
const rows: string[] = [];
function bit(b: boolean): string { return b ? "1" : "0"; }
rows.push(bit(NO_TASK === t1.link) + bit(NO_TASK !== t1.link) + bit(NO_TASK == t1.link) + bit(NO_TASK != t1.link));
rows.push(bit(NO_TASK === t2.link) + bit(NO_TASK !== t2.link) + bit(NO_TASK == t2.link) + bit(NO_TASK != t2.link));
rows.push(bit(t1.work === NO_WORK) + bit(t1.work == NO_TASK) + bit(t1.link === t2) + bit(t1.link === t1));
rows.push(bit(t1.flag === false) + bit(t1.flag !== true) + bit(t1.flag == (0 as any)) + bit(t2.flag === t1.flag));
let pz: number = 0;
let nz: number = -0;
let nan: number = NaN;
rows.push(bit(pz === nz) + bit(nan === nan) + bit(nan !== nan) + bit(pz == nz));
const sa: string = LONG;
const sb: string = buildLong();
rows.push(bit(sa === sb) + bit(sa !== sb) + bit(sa == sb) + bit(sa === "a"));
const ba: bigint = 1n;
const bb: bigint = bigAtRunTime(1);
rows.push(bit(ba === bb) + bit(ba !== bb) + bit(ba == bb) + bit(bb === bigAtRunTime(2)));
const oa: object = objA;
const ob: object = objB;
rows.push(bit(oa === ob) + bit(oa === objA) + bit(oa !== null) + bit(ob == undefined));
const maybe: Task | null = Math.random() < 2 ? null : t1;
rows.push(bit(maybe === null) + bit(maybe === NO_TASK) + bit(maybe == undefined) + bit(maybe !== t1));
const sv: symbol = sym;
rows.push(bit(sv === sym) + bit(sv === (Symbol("s") as symbol)) + bit((sv as any) == null) + bit((sv as any) !== undefined));
console.log(rows.join(" "));
