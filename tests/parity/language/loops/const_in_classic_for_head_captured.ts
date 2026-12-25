// Closures that outlive a classic `for` keep the `const` names of its head, and
// cannot assign them. The same head in an async function, with an await in the body.
const attempt = (run: () => any) => {
  try {
    return run();
  } catch (e: any) {
    return e.name;
  }
};

function captured(source: any): any[] {
  const kept: any[] = [];
  for (const [a, { b }] = source, box = { n: 0 }; box.n < 3; box.n++) {
    kept.push({ read: () => [a, b, box.n].join(), write: () => { (a as any) = 9; }, writeB: () => { (b as any)++; } });
  }
  return kept;
}
const first = captured([1, { b: "x" }]);
const second = captured([2, { b: "y" }]);
for (const k of [...first, ...second]) {
  console.log(k.read(), attempt(k.write), attempt(k.writeB), k.read());
}

async function awaited(source: any): Promise<any[]> {
  const kept: any[] = [];
  for (const { a, list: [b] } = source, box = { n: 0 }; box.n < 2; box.n++) {
    const before = a + b;
    await null;
    kept.push(() => [before, a, b, box.n].join());
    kept.push(() => { (b as any) = 9; });
  }
  return kept;
}
for (const k of await awaited({ a: 1, list: [2] })) console.log(attempt(k));

async function assigned(): Promise<string> {
  let runs = 0;
  try {
    for (const { i } = { i: 0 }; i < 3; (i as any)++) {
      await null;
      runs++;
    }
  } catch (e: any) {
    return [runs, e.name].join();
  }
  return "no error";
}
console.log(await assigned());

async function named(): Promise<string> {
  let read = () => 0;
  try {
    for (const i = 5; ; ) {
      read = () => i;
      await null;
      (i as any) = 6;
      return "no error";
    }
  } catch (e: any) {
    return [read(), e.name].join();
  }
}
console.log(await named());
