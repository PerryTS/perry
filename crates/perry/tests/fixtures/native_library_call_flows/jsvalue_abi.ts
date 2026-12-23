import { second } from "natfix";

// Each value crosses as a "jsvalue" parameter and comes back as the return.
const obj = { k: 1 };
const values: any[] = [undefined, null, true, false, -0, 7, 2.5, NaN, "hi", "a longer string", obj, [1, 2], 10n];
for (const v of values) {
  const r = second("first", v);
  console.log(typeof r, Object.is(r, v));
}
console.log(second(1, obj) === obj, second(obj, 1));
