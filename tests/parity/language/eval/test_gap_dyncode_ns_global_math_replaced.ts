// Program code replaces the global Math binding with an ordinary object while
// interpreted code may run; a direct Math call must read the new binding.
// Then the program redefines JSON through Object.defineProperty on globalThis.
// (Interpreted code rebinding a realm global is a program design flaw the
// compiler does not cover, owner rule 2026-11-29: it is not asserted here.)
console.log(Math.abs(-3), Math.floor(2.5), JSON.stringify([1]));
const body = process.argv[2] || "return typeof Math.abs;";
console.log(new Function(body)());
const g: any = globalThis;
const mathKey = process.argv[3] || "Math";
const floor = Math.floor;
g[mathKey] = { abs: function (v: number) { return "abs" + v; }, floor };
console.log(Math.abs(-3), Math.floor(2.5));
function absOf(v: number) {
    return Math.abs(v);
}
console.log(absOf(-7));
console.log(new Function(body)());
Object.defineProperty(globalThis, process.argv[4] || "JSON", {
    value: { stringify: function () { return "J"; } },
    configurable: true,
    writable: true,
});
console.log(JSON.stringify([1]));
