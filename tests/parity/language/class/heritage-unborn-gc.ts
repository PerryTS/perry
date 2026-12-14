// R-HERITAGE-UNBORN under allocation pressure: the realm and the parent
// prototypes are born lazily, at the first use, while garbage is collected.
class Failure extends Error {
  step: number;
  constructor(step: number) {
    super("step " + step);
    this.step = step;
    this.name = "Failure";
  }
}
class Counts extends Map<number, number> {}

let junk: number[][] = [];
for (let i = 0; i < 20000; i++) {
  junk.push([i, i * 2, i * 3]);
  if (junk.length > 500) junk = [];
}
const made: Failure[] = [];
const counts = new Counts();
for (let i = 0; i < 3000; i++) {
  const f = new Failure(i);
  if (i % 100 === 0) made.push(f);
  counts.set(i % 7, (counts.get(i % 7) ?? 0) + 1);
  junk.push([i]);
  if (junk.length > 500) junk = [];
}
console.log(made.length, made[29].message, made[29].name, made[29] instanceof Error, made[29].step);
console.log(counts.size, counts.get(3), counts instanceof Map, Object.getPrototypeOf(Counts.prototype) === Map.prototype);
console.log(String(made[5]), Object.getPrototypeOf(Failure) === Error);
