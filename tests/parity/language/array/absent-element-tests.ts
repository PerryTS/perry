// A read past the end of an array of numbers is `undefined`, also where only the
// value of the binding, and no declared type, says that the elements are numbers.
const show = (tag: string, ...values: unknown[]): void => console.log(tag, values.map((v) => typeof v + ":" + String(v)).join(" "));

async function* tests(i: number) {
  yield 0;
  const a = [10, 20, 30];
  yield a[i] === undefined;
  yield a[i] !== undefined;
  yield undefined === a[i];
  yield a[i] == null;
  yield a[i] != null;
  yield a[i] === null;
  yield a[i] === a[i];
  yield a[i] ? "truthy" : "falsy";
  yield !a[i];
  yield a[i] ?? "none";
  yield a[i] || "none";
  yield typeof a[i];
  if (a[i] === undefined) yield "absent"; else yield "present";
  let steps = 0;
  while (a[i + steps] !== undefined) steps++;
  yield steps;
}
async function* constantKey() { yield 0; const a = [10, 20, 30]; yield a[5] === undefined; yield a[1] === undefined; yield a[2] != null; }
async function* pushed(n: number, i: number) { yield 0; const a: number[] = []; for (let k = 0; k < n; k++) a.push(k); yield a[i] === undefined; yield Math.max(a[i], 1); }
async function* bytes(i: number) { yield 0; const a = new Uint8Array(3); yield a[i] === undefined; yield a[i] == null; yield Math.abs(a[i]); }

// An index below the length may name a hole, which is `undefined` as well.
function count(tag: string, a: number[]) {
  let absent = 0, nullish = 0, truthy = 0, equal = 0, sum = 0;
  const numbers: number[] = [];
  for (let i = 0; i < a.length; i++) {
    if (a[i] === undefined) absent++;
    if (a[i] == null) nullish++;
    if (a[i]) truthy++;
    if (a[i] === a[i]) equal++;
    sum += a[i] ?? 100;
    numbers.push(Math.abs(a[i]), a[i] + 1, a[i] * 2, a[i] % 2);
  }
  return [tag, absent, nullish, truthy, equal, sum, numbers.join()];
}
async function* holes() {
  yield 0;
  const born = new Array<number>(3);
  born[1] = 5;
  let absent = 0, nullish = 0;
  for (let i = 0; i < born.length; i++) { if (born[i] === undefined) absent++; if (born[i] == null) nullish++; yield Math.abs(born[i]); }
  yield absent + nullish * 10;
  const literal = [1, , 3] as number[];
  absent = 0;
  for (let i = 0; i < literal.length; i++) if (literal[i] === undefined) absent++;
  yield absent;
  const deleted = [1, 2, 3];
  delete (deleted as any)[1];
  absent = 0;
  for (let i = 0; i < deleted.length; i++) if (deleted[i] === undefined) absent++;
  yield absent;
  const gap: number[] = [];
  gap.push(1);
  gap[3] = 4;
  absent = 0;
  for (let i = 0; i < gap.length; i++) if (gap[i] === undefined) absent++;
  yield absent;
  const longer = [1, 2];
  longer.length = 4;
  absent = 0;
  for (let i = 0; i < longer.length; i++) if (longer[i] === undefined) absent++;
  yield absent;
  yield* count("in a call", born);
}

// Number contexts convert the absent element to NaN.
async function* numbers(i: number) {
  yield 0;
  const a = [10, 20, 30];
  yield Math.abs(a[i]);
  yield Math.min(a[i], 5);
  yield -a[i];
  yield a[i] + 1;
  yield a[i] * 2;
  yield a[i] % 7;
  yield a[i] | 0;
  yield a[i] < 15;
}

// The last page of a list: the loop ends at the first absent price.
async function* totals(prices: number[]) {
  yield 0;
  const own = [...prices, 5];
  let sum = 0;
  for (let i = 0; own[i] !== undefined; i++) { sum += own[i]; if (i > 9) break; }
  yield sum;
}

function* plain(i: number) { yield 0; const a = [10, 20, 30]; yield a[i] === undefined; yield Math.abs(a[i]); }
async function awaited(i: number) { await 0; const a = [10, 20, 30]; return [a[i] === undefined, a[i] == null, Math.abs(a[i])]; }
function closure(i: number) { const a = [10, 20, 30]; const read = () => [a[i] === undefined, a[i] == null, Math.abs(a[i])]; return read(); }

async function all(tag: string, source: AsyncGenerator<unknown> | Generator<unknown>) {
  const values: unknown[] = [];
  for await (const v of source) values.push(v);
  show(tag, ...values);
}
async function main(): Promise<void> {
  for (const i of [1, 3, 7, -1]) {
    await all("tests", tests(i));
    await all("bytes", bytes(i));
    await all("numbers", numbers(i));
    await all("plain", plain(i));
    show("awaited", ...(await awaited(i)));
    show("closure", ...closure(i));
  }
  await all("constantKey", constantKey());
  for (const i of [3, 4]) await all("pushed", pushed(4, i));
  await all("holes", holes());
  show("plain holes", ...count("new", new Array<number>(2)), ...count("literal", [1, , 3] as number[]));
  await all("totals", totals([1, 2]));
}
main();
