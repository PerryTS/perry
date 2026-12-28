const g = Object.getPrototypeOf(function* () {});
const a = Object.getPrototypeOf(async function () {});
const ag = Object.getPrototypeOf(async function* () {});
// The key is not known to the compiler; the write is compiled code.
const key = process.argv[2] || "call";
g[key] = function () { return 915; };
a[key] = function () { return 916; };
ag[key] = function () { return 917; };
const generator = (function* () { yield 1; }).call(null);
const asyncFunction = (async function () { return 1; }).call(null);
const asyncArrow = (async () => 1).call(null);
const asyncGenerator = (async function* () { yield 1; }).call(null);
const restore = () => { delete g[key]; delete a[key]; delete ag[key]; };
restore();
console.log(generator, asyncFunction, asyncArrow, asyncGenerator);
g[key] = undefined;
a[key] = 17;
let genError = "no throw";
let asyncError = "no throw";
try { (function* () { yield 1; }).call(null); } catch (e) { genError = e.name; }
try { (async function () { return 1; }).call(null); } catch (e) { asyncError = e.name; }
restore();
console.log(genError, asyncError);
// Code run from text adds no member to them: a TypeError (Node lets it through).
for (const target of ["g", "a", "ag"]) {
  const code = process.argv[3] || target + ".call = function () { return 918; };";
  try {
    new Function("g", "a", "ag", code)(g, a, ag);
    console.log(target, "added");
  } catch (e) { console.log(target, e.name + ": " + e.message); }
}
console.log(typeof (function* () { yield 1; }).call(null).next, Object.hasOwn(g, "call"), Object.hasOwn(a, "call"), Object.hasOwn(ag, "call"));
