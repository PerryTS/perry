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
