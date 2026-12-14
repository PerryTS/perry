// Regression tests for #6649 (pi wall #4): module-scope ARRAY-destructured bindings read from
// function bodies.
function probe(label: string, fn: () => unknown): void {
  try {
    console.log(label, "ok", String(fn()));
  } catch (e) {
    const err = e as Error;
    console.log(label, "throw", err.name, err.message);
  }
}
const vals: any[] = [1n, 2, "3", 3n];
const big: any = vals[0];
const num: any = vals[1];
const str: any = vals[2];
const big2: any = vals[3];
probe("ushr big num", () => big >>> num);
probe("ushr num big", () => num >>> big);
probe("ushr big str", () => big >>> str);
probe("ushr big big", () => big >>> big2);
probe("ushr num num", () => num >>> 1);
