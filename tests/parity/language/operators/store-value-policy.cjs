function put(a, k, v) { return (a[k] = v); }
function strict(a, k, v) { "use strict"; return (a[k] = v); }
const frozen = Object.freeze([1, 2]);
for (const key of ["extra", "length", "0"]) {
    console.log(put(frozen, key, 1), frozen.length, frozen.extra);
    try { strict(frozen, key, 1); console.log("missed"); }
    catch (e) { console.log(e.name); }
}
const a = [1, 2, 3];
console.log(put(a, "length", 1), a.length);
let seen;
Object.defineProperty(Array.prototype, "inherited", {
    set(value) { seen = value; }, configurable: true
});
console.log(put(a, "inherited", 7), seen, Object.hasOwn(a, "inherited"));
delete Array.prototype.inherited;
