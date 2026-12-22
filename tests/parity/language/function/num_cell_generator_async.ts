// Captured Number bindings updated inside generator and async closures.
function* gen() {
  let n = 0;
  const bump = () => ++n;
  while (n < 5) {
    yield bump();
    n += 0.5;
  }
  return n;
}
console.log([...gen()].join(","));

function genCapture() {
  let c = 100;
  function* g() {
    for (let i = 0; i < 3; i++) { c--; yield c; }
  }
  const out = [...g()];
  c += 1000;
  return out.join(",") + " " + c;
}
console.log(genCapture());

async function asyncCell() {
  let total = 0;
  const add = async (k: number) => {
    await null;
    total += k;
    total++;
    return total;
  };
  await add(1);
  await add(2);
  const r = await Promise.all([add(3), add(4)]);
  return r.join(",") + " " + total;
}
asyncCell().then(v => console.log(v));
