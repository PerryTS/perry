// Recursion through array callbacks, then far past the engine stack. 1600 is well
// below what Chromium and WebKit reach at the call site (2650 and up) and well
// above what runtime callback frames allow (about 1000).
function viaMap(d: number): number { return d === 0 ? 0 : [d - 1].map(x => viaMap(x))[0] + 1; }
function viaForEach(d: number): number {
    let r = 0;
    if (d > 0) [d - 1].forEach(x => { r = viaForEach(x) + 1; });
    return r;
}
function viaReduce(d: number): number { return d === 0 ? 0 : [d - 1].reduce((a, x) => a + viaReduce(x), 1); }
function viaFunction(d: number): number { return d === 0 ? 0 : [d - 1].map(function (x) { return viaFunction(x); })[0] + 1; }
function viaSeedless(d: number): number { return d === 0 ? 0 : [1, d - 1].reduce((a, x) => a + viaSeedless(x)); }

console.log(viaMap(1600), viaForEach(1600), viaReduce(1600), viaFunction(1600), viaSeedless(1600));
console.log(viaMap(1000000));
