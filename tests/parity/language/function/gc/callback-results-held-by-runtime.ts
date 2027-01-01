// A built-in that calls back holds the result it builds in a handle of its own
// frame. The callbacks here allocate, so a collection can start in each of them
// while no compiled frame knows that result. The WASI stress suite also runs
// this with the handles switched off, and it must go wrong then.
const word = (i: number) => "w".repeat(20) + String(i);
const source = Array.from({ length: 40 }, (_, i) => i);

const mapped = source.map((i) => [word(i), word(i + 1)]);
console.log(mapped.length, mapped.every((p, i) => p[0] === word(i) && p[1] === word(i + 1)));

const kept = source.filter((i) => word(i).length === 21);
console.log(kept.join());

const flat = source.flatMap((i) => [word(i), i]);
console.log(flat.length, flat[0], flat[78]);

const made = Array.from(new Set(source), (i) => ({ name: word(i) }));
console.log(made.map((o) => o.name.length).join());

console.log("a-b-c-d-e-f".replace(/[a-f]/g, (c) => c + word(c.charCodeAt(0))));

console.log(JSON.stringify({ list: source.slice(0, 6).map((i) => ({ toJSON: () => [word(i)] })) }));

const groups = Object.groupBy(source, (i) => word(i % 3));
console.log(Object.keys(groups).join(), groups[word(1)]!.length);
