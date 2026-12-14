// `in` and has-own on function objects on their family word, and after a
// key edit moves them off it (FLOOR5B arm (a)).
function plain() {}
const arrow = () => 1;
const obj = { method() { return 1; } };
async function asyncFn() {}
function* gen() {}
async function* agen() {}
const bound = plain.bind(null);
class Q {}
const fns: any[] = [plain, arrow, obj.method, asyncFn, gen, agen, bound, Q, Math.max];
const names = ["plain", "arrow", "method", "async", "gen", "agen", "bound", "Q", "max"];
const keys = ["length", "name", "prototype", "call", "apply", "constructor", "zz", "toString", "caller", "arguments"];
function row(label: string, f: any): string {
  let s = label + ":";
  for (let k = 0; k < keys.length; k++) {
    const key = keys[k];
    s += " " + key + "=" + (key in f ? 1 : 0) + (f.hasOwnProperty(key) ? 1 : 0) + (Object.hasOwn(f, key) ? 1 : 0);
  }
  return s;
}
for (let r = 0; r < 3; r++) {
  for (let i = 0; i < fns.length; i++) console.log(row(names[i], fns[i]));
}
// Reads of every kind first (warm reads): the family records are derived,
// so the edits below meet records that can answer.
let warm = "";
for (let r = 0; r < 3; r++) {
  for (let i = 0; i < fns.length; i++) {
    const f = fns[i];
    warm += typeof f.length + typeof f.name + typeof f.prototype + typeof f.zz + typeof f.call;
  }
}
console.log("warm reads", warm.length);
// Edits: each moves the function off its family word.
function d1() {}
delete (d1 as any).name;
console.log(row("d1 delete name", d1), "name" in d1, d1.hasOwnProperty("name"));
const d2 = () => 2;
delete (d2 as any).length;
console.log(row("d2 delete length", d2));
function d3() {}
Object.defineProperty(d3, "length", { value: 3 });
console.log(row("d3 define length", d3), d3.length);
const d4 = () => 4;
(d4 as any).prototype = 5;
console.log(row("d4 arrow prototype", d4), (d4 as any).prototype);
const d5 = { m() {} }.m;
(d5 as any).zz = 1;
console.log(row("d5 method zz", d5));
async function d6() {}
(d6 as any).prototype = {};
console.log(row("d6 async prototype", d6));
function d7() {}
const b7 = d7.bind(null);
console.log(row("b7 before name", b7), b7.name);
console.log(row("b7 after name", b7));
function* d8() {}
const p8 = d8.prototype;
console.log(row("d8 gen read prototype", d8), p8 === d8.prototype);
// The same site sees a family word and an edited word in turn.
const mixed: any[] = [plain, d1, arrow, d4, gen, d8, bound, b7];
for (let r = 0; r < 2; r++) {
  let s = "";
  for (let i = 0; i < mixed.length; i++) {
    for (let k = 0; k < keys.length; k++) s += (keys[k] in mixed[i] ? 1 : 0) + "" + (mixed[i].hasOwnProperty(keys[k]) ? 1 : 0);
    s += "|";
  }
  console.log("mixed", s);
}
// Dictionary words (a symbol key, an accessor): no ordinary record, off
// the family word; the store answers, never the family record.
function d7() {}
(d7 as any)[Symbol.iterator] = 1;
delete (d7 as any).name;
console.log(row("d7 symbol+delete name", d7), d7.hasOwnProperty("name"), Object.hasOwn(d7, "length"));
function d8() {}
Object.defineProperty(d8, "zz", { get() { return 8; }, configurable: true });
console.log(row("d8 accessor zz", d8), d8.hasOwnProperty("zz"), "zz" in d8, d8.hasOwnProperty("name"));
// A deleted own key with no chain to inherit it from: `in` must say absent.
function d9() {}
delete (d9 as any).name;
Object.setPrototypeOf(d9, null);
console.log("d9 delete name, null proto", "name" in d9, "length" in d9, "call" in d9);
