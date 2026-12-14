// Recursion through array callbacks to a depth Node reaches, then far past it.
function viaMap(d: number): number { return d === 0 ? 0 : [d - 1].map(x => viaMap(x))[0] + 1; }
function viaForEach(d: number): number {
    let r = 0;
    if (d > 0) [d - 1].forEach(x => { r = viaForEach(x) + 1; });
    return r;
}
function viaReduce(d: number): number { return d === 0 ? 0 : [d - 1].reduce((a, x) => a + viaReduce(x), 1); }

console.log(viaMap(2000), viaForEach(2000), viaReduce(2000));
console.log(viaMap(1000000));
