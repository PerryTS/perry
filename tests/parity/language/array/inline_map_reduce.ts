// `map` and `reduce` with an arrow literal run as a loop at the call site.
const a: any[] = [1, 2.5, "s", null, undefined, { k: 1 }];
console.log(JSON.stringify(a.map(x => x)), JSON.stringify(a.map((x, i) => i)));
console.log(JSON.stringify([1, 2].map((x, i, all) => x + all.length)), JSON.stringify([].map(x => x)));
let offset = 10;
console.log(JSON.stringify([1, 2].map(x => x + offset)));

const holes = [1, , 3];
const mapped = holes.map(x => x! * 2);
console.log(mapped.length, 1 in mapped, mapped);

const grow = [1, 2, 3];
console.log(grow.map(x => (grow.push(x), x)), grow.length);
const shrink = [1, 2, 3, 4];
console.log(shrink.map(x => (shrink.pop(), x)));

// Allocating callbacks: the source, the result and the accumulator stay rooted.
const big = Array.from({ length: 20000 }, (_, i) => i);
const strings = big.map(i => "v" + i);
console.log(strings.length, strings[0], strings[19999]);
console.log(big.reduce((acc, i) => acc + "" + (i % 10), "").length);
console.log(big.reduce((acc, i) => (acc.push({ i }), acc), [] as any[])[19999].i);

console.log([1, 2, 3].reduce((acc, x, i, all) => acc + x * i + all.length, 100));
console.log([].reduce((acc, x) => acc, "empty"), [1, , 3].reduce((acc, x) => acc + x!, 0));

class Tagged extends Array {}
const tagged = Tagged.from([1, 2]).map(x => x + 1);
console.log(tagged.constructor.name, tagged.length);
const own: any = [1, 2];
own.constructor = { [Symbol.species]: function (n: number) { return { made: n }; } };
console.log(JSON.stringify(own.map((x: number) => x * 3)));

try {
    [1].map(x => { throw new Error("from map " + x); });
} catch (e: any) {
    console.log(e.message);
}
try {
    [1].reduce((acc, x) => { throw new Error("from reduce " + x); }, 0);
} catch (e: any) {
    console.log(e.message);
}
console.log([3, 4].map(x => x * 2).reduce((acc, x) => acc + x, 0));

// A capturing `reduce` arrow.
let step = 100;
console.log([1, 2, 3].reduce((acc, x) => (step++, acc + x + step), 0), step);

// Receivers the call site does not admit take the checked `reduce` entry.
const sub: any = Tagged.from([1, 2, 3]);
console.log(sub.reduce((acc: number, x: number, i: number) => acc + x * i + step, 0));
const named: any = [1, 2, 3];
named.extra = true;
console.log(named.reduce((acc: string, x: number) => acc + x + step, ""));

// A sparse array: the result is as long as the source and keeps its holes.
const sparse: number[] = [];
sparse[3000000] = 7;
const doubled = sparse.map(x => x * 2);
console.log(sparse.length, doubled.length, doubled[3000000], 0 in doubled, Object.keys(doubled).join());
console.log(sparse.reduce((acc, x) => acc + x, 1));

// The method is read before the initial value is evaluated, so a `reduce` the
// seed installs is not the one called.
function install(a: any): number {
    a.reduce = () => 99;
    return 0;
}
const late: any = [1, 2];
console.log(late.reduce((s: number, x: number) => s + x, install(late)));
const lateTyped = [1, 2];
console.log(lateTyped.reduce((s, x) => s + x, install(lateTyped)));

// Function expressions: their own `this`, `new.target` and name.
console.log([1, 2].map(function (x) { return this === undefined ? x : -x; }));
console.log([3, 4].map(function fact(n: number): number { return n <= 1 ? 1 : n * fact(n - 1); }));
console.log([1, 2].map(function (x) { return x + arguments.length; }));
console.log([1, 2].map(function (this: any, x) { return this.base + x; }, { base: 10 }));
function Ctor() {
    [1].forEach(function () { console.log(new.target === undefined); });
}
new (Ctor as any)();
let seen = 0;
[1, 2].forEach(function (x, i, all) { seen += x * i + all.length; });
console.log(seen, [1, 2].some(function (x) { return x > 1; }), [1, 2].every(function (x) { return x > 1; }));
console.log([1, 2, 3].reduce(function (acc, x) { return acc + x; }, 10));

// `reduce` without an initial value starts from the first present element.
console.log([5].reduce((a, x) => a + x), [1, 2, 3].reduce((a, x, i) => a * 10 + x + i));
console.log([, , 4, , 5].reduce((a, x) => a! + x!), ["a", "b"].reduce(function (a, x) { return a + x; }));
console.log([undefined, 1].reduce((a: any, x: any) => String(a) + x));
for (const empty of [[], new Array(3)]) {
    try {
        (empty as number[]).reduce((a, x) => a + x);
    } catch (e: any) {
        console.log(e.constructor.name, e.message);
    }
}

// Receivers the call site does not admit take the checked seedless entry.
const bytes: any = new Uint8Array([200, 100, 1]);
console.log(bytes.reduce((a: number, x: number) => a + x));
const subSeedless: any = Tagged.from([1, 2, 3]);
console.log(subSeedless.reduce((a: number, x: number, i: number) => a * 10 + x + i));
const proxied: any = new Proxy([4, 5, 6], {});
console.log(proxied.reduce((a: number, x: number) => a * 10 + x));
// A re-parented array reads its own `reduce`. (Replacing the built-in
// `Array.prototype.reduce` is rejected in a compiled program.)
const reparented: any = Object.setPrototypeOf([1, 2], Object.create(Array.prototype, {
    reduce: { value: (callback: any) => "own " + callback(1, 2) },
}));
console.log(reparented.reduce((a: number, x: number) => a + x));

// The bound is the length at entry, and removed elements are not visited.
const cut = [1, 2, 3, 4];
const visited: number[] = [];
console.log(cut.reduce((a, x) => (visited.push(x), (cut.length = 2), a + x)), visited.join(), cut.length);
const emptied: number[] = [7, 8, 9];
console.log(emptied.reduce((a, x) => (emptied.splice(0), a + x)), emptied.length);
const deleted = [1, 2, 3, 4];
delete (deleted as any)[0];
delete (deleted as any)[1];
console.log(deleted.reduce((a, x, i) => a * 10 + x + i));
