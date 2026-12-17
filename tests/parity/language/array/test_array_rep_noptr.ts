// R-NOPTR-ELEM: plain Arrays whose elements are never pointers (booleans,
// null, undefined, numbers) take the Boxed store without testing the old
// element; Arrays that get an object, string, BigInt or Symbol stored by any
// path (index store, push, unshift, splice, fill, defineProperty,
// Object.assign, Reflect.set) keep the tested store. Allocation between the
// stores lets a collection see any pointer the store would have retired.
{
function churn(n) { let s = 0; for (let i = 0; i < n; i++) { const o = { x: i, y: [i], z: "s" + i }; s += o.y[0] + o.z.length; } return s; }
function sieve(flags, size) {
  let c = 0;
  for (let i = 2; i <= size; i += 1) {
    if (flags[i - 1]) { c += 1; let k = i + i; while (k <= size) { flags[k - 1] = false; k += i; } }
  }
  return c;
}
function falseAll(a, n) { for (let i = 0; i < n; i++) a[i] = false; return a; }
function nullStep(a, from, step) { for (let k = from; k < a.length; k += step) a[k] = null; return a; }
// The negative controls' own store functions: a parameter's facts join
// every Array it receives, so the controls do not share the ones above.
function falseAllN(a, n) { for (let i = 0; i < n; i++) a[i] = false; return a; }
function nullStepN(a, from, step) { for (let k = from; k < a.length; k += step) a[k] = null; return a; }
function show(tag, a) {
  console.log(tag, a.length, JSON.stringify(a.map((x) => x === undefined ? "u" : typeof x === "bigint" ? x + "n" : typeof x === "symbol" ? String(x) : x)), a.map((x) => typeof x).join(","));
}
// The Sieve shape: a loop fill, then flag stores.
const flags = new Array(3000);
for (let i = 0; i < 3000; i++) flags[i] = true;
console.log("sieve", sieve(flags, 3000), flags.filter((x) => x).length);
// Specials and numbers (doubles, int32 values) overwritten by specials.
const mixed = [true, false, null, undefined, 1.5, 7, -0, NaN];
churn(2000); falseAll(mixed, 8); show("mixed", mixed);
const nums = [1, 2, 3, 4, 5, 6];
nums[2] = true; churn(2000); nullStep(nums, 0, 2); show("nums", nums);
// Holes and growth.
const holes = new Array(6); holes[1] = true; nullStep(holes, 0, 3); show("holes", holes);
const grow = [true]; for (let i = 0; i < 9; i++) grow.push(i % 2 === 0); falseAll(grow, 12); show("grow", grow);

// Negative controls: a pointer stored later by each path.
const byIndex = [true, true, true, true]; byIndex[2] = { id: 2 };
churn(3000); falseAllN(byIndex, 3); churn(3000); show("byIndex", byIndex);
const byPush = [true, true]; byPush.push({ id: 9 }, "s"); churn(3000); nullStepN(byPush, 0, 1); show("byPush", byPush);
const byUnshift = [true, true]; byUnshift.unshift([1, 2]); churn(3000); falseAllN(byUnshift, 2); show("byUnshift", byUnshift);
const bySplice = [true, true, true]; bySplice.splice(1, 1, { id: 1 }); churn(3000); nullStepN(bySplice, 0, 2); show("bySplice", bySplice);
const byFill = [true, true, true]; byFill.fill("x" + byFill.length, 1); churn(3000); falseAllN(byFill, 2); show("byFill", byFill);
const byDefine = [true, true, true]; Object.defineProperty(byDefine, "1", { value: { id: 3 }, writable: true, enumerable: true, configurable: true });
churn(3000); falseAllN(byDefine, 1); show("byDefine", byDefine);
const byAssign = [true, true, true]; Object.assign(byAssign, { 0: { id: 4 } }); churn(3000); falseAllN(byAssign, 3); show("byAssign", byAssign);
const byReflect = [true, true, true]; Reflect.set(byReflect, 2, ["r"]); churn(3000); nullStepN(byReflect, 1, 2); show("byReflect", byReflect);
const byBig = [true, true]; byBig[0] = 10n ** 20n; churn(3000); falseAllN(byBig, 1); show("byBig", byBig);
const bySym = [true, true]; bySym[1] = Symbol("s"); churn(3000); nullStepN(bySym, 0, 1); show("bySym", bySym);
let keep = null;
const byCopy = [true, true, true]; const src = [{ id: 5 }]; byCopy[1] = src[0]; keep = byCopy[1]; churn(3000); falseAllN(byCopy, 3); show("byCopy", byCopy);
console.log("keep", keep.id, churn(10));
}
