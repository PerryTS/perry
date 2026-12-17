// R-INT-CELL exclusion: cells a generator or an async body declares or
// captures keep their ordinary storage.
function* gen(limit: number) {
  let n = 0;
  const bump = () => {
    n = (n + 1) & 255;
  };
  for (let i = 0; i < limit; i++) {
    bump();
    yield n;
  }
}
function outer() {
  let k = 0;
  const inc = () => {
    k = (k + 2) & 1023;
  };
  async function viaAsync() {
    inc();
    await null;
    inc();
    return k;
  }
  return { viaAsync, get: () => k };
}
const g = [...gen(300)];
console.log(g.length, g[0], g[255], g[256], g[299]);
const o = outer();
o.viaAsync().then((v) => console.log("async", v, o.get()));
