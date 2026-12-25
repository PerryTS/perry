// Objects born with numbers only, whose late key then gets a fresh object.
// They survive into the old generation before the add in one half of the cases.
function numbers(a: number, b: number): any {
    const o: any = { left: a, right: b };
    return o;
}
function addNew(i: number): any {
    const o: any = { left: i, right: i + 1 };
    o.payload = { at: i, tail: [i, { deep: i }] };
    return o;
}
function slowBirth(i: number): any {
    const o: any = { left: i, right: i + 1 };
    const junk: any[] = [];
    for (let j = 0; j < 400; j++) junk.push({ j, s: [j] });
    o.payload = { at: i + junk.length - 400, tail: [i, { deep: i }] };
    return o;
}
let bad = 0;
function check(o: any, i: number): void {
    const p = o.payload;
    if (o.left !== i || o.right !== i + 1 || p.at !== i || p.tail[0] !== i || p.tail[1].deep !== i) bad++;
}
const kept: any[] = [];
for (let i = 0; i < 300000; i++) {
    const o = addNew(i);
    if (i % 10 === 0) kept.push(o);
}
for (let i = 0; i < kept.length; i++) check(kept[i], i * 10);
const slow: any[] = [];
for (let i = 0; i < 20000; i++) slow.push(slowBirth(i));
for (let i = 0; i < slow.length; i++) check(slow[i], i);
const old: any[] = [];
for (let i = 0; i < 50000; i++) old.push(numbers(i, i + 1));
let churn = 0;
for (let i = 0; i < 2000000; i++) churn += [i, { i }].length;
for (let i = 0; i < old.length; i++) old[i].payload = { at: i, tail: [i, { deep: i }] };
for (let i = 0; i < 2000000; i++) churn += [i, { i }].length;
const g = (globalThis as any).gc;
if (typeof g === "function") g();
for (let i = 0; i < old.length; i++) check(old[i], i);
for (let i = 0; i < slow.length; i++) check(slow[i], i);
console.log(kept.length, slow.length, old.length, churn, "bad", bad);
