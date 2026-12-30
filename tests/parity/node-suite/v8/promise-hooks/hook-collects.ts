// Promise hooks allocate much more than the young space holds. The
// promises around them and the other hooks keep their values.
import { promiseHooks } from "node:v8";

function work(): number {
  let rows = 0;
  for (let i = 0; i < 25; i++) {
    const batch: object[] = [];
    for (let j = 0; j < 20000; j++) batch.push({ j });
    rows += batch.length;
  }
  return rows;
}

const seen = { init: 0, before: 0, after: 0, settled: 0 };
const hookNamed = (name: keyof typeof seen) => () => {
  if (seen[name]++ < 12) work();
};
const options = Object.create(null);
for (const name of ["init", "before", "after", "settled"] as const) {
  Object.defineProperty(options, name, {
    get() {
      work();
      return hookNamed(name);
    },
  });
}

async function wrap(n: number): Promise<{ n: number }> {
  const value = await Promise.resolve({ n });
  return { n: value.n };
}

const stopFirst = promiseHooks.createHook(options);
const stopSecond = promiseHooks.createHook({ settled: hookNamed("settled") });
let sum = 0;
for (let i = 0; i < 6; i++) sum += (await wrap(i)).n;
const all = await Promise.all([wrap(1), wrap(2)].map((p) => p.then((x) => ({ y: x.n }))));
stopFirst();
stopSecond();
console.log(sum, all);
console.log(Object.values(seen).every((count) => count > 0));
