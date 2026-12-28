// for-of over array.entries() reads the live array by index.
function pairs(a: any[], step: (i: number, v: any) => boolean | void): string {
  let out = "";
  for (const [i, v] of a.entries()) {
    if (step(i, v)) break;
    out += `${i}:${String(v)};`;
  }
  return out;
}
const nothing = () => {};
console.log(pairs([1, "two", null, undefined], nothing));
console.log(pairs([1, , 3], nothing));
console.log(pairs([], nothing));
const grown = [1, 2];
console.log(pairs(grown, () => void (grown.length < 5 && grown.push(9))));
const cut = [1, 2, 3, 4];
console.log(pairs(cut, () => void cut.pop()));
const moved = [1, 2, 3, 4];
console.log(pairs(moved, (i) => void (i === 0 && moved.shift())));
console.log(pairs([5, 6, 7], (i) => i === 1));

const names: string[] = ["x", "y", "z"];
for (const [i] of names.entries()) console.log(i);
for (const [, v] of names.entries()) console.log(v);
for (const e of names.entries()) console.log(e, e.length);
const kept: any[] = [];
for (const e of names.entries()) kept.push(e);
kept[0][1] = "changed";
console.log(kept, names);
for (const [i, v] of names.entries()) kept[i] = () => v + i;
console.log(kept.map((f) => f()).join());

const own: any = [1, 2];
own.entries = () => [["own", 1]];
for (const [i, v] of own.entries()) console.log(i, v);
class Sub extends Array<any> {
  entries(): any {
    return [["sub", this.length]];
  }
}
const sub = Sub.from([1, 2, 3]) as Sub;
for (const [i, v] of sub.entries()) console.log(i, v);
function any(a: any[]) {
  let out = "";
  for (const [i, v] of a.entries()) out += `${i}:${v};`;
  return out;
}
console.log(any(new Map([["k", "v"]]) as any), any(new Uint8Array([4, 5]) as any));
try {
  any(5 as any);
} catch (e: any) {
  console.log(e.name);
}
function* walk(a: string[]) {
  for (const [i, v] of a.entries()) yield i + v;
}
console.log([...walk(names)].join());
let total = 0;
const rows = Array.from({ length: 400 }, (_, i) => ({ n: i }));
for (let r = 0; r < 3; r++) {
  for (const [i, row] of rows.entries()) {
    const garbage = [i, row, String(i)];
    total += (garbage[1] as any).n + i;
  }
}
console.log(total);
async function later(a: any[]) {
  let out = "";
  for (const [i, v] of a.entries()) out += i + ":" + (await v) + ";";
  return out;
}
later([1, Promise.resolve(2)]).then((r) => console.log(r));
