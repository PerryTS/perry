// Probe the callback list of each algorithm independently.
for (const a of [[2, 1], new Uint8Array([2, 1])]) {
    const kind = Array.isArray(a) ? "array" : "typed";
    for (const op of ["sort", "toSorted"]) {
        a[op](function(x, y, z) {
            console.log(kind, op, arguments.length, x + y, z);
            return x - y;
        });
    }
    const recv = {};
    for (const op of ["map", "filter", "forEach", "every", "some", "find", "findLast", "findIndex", "findLastIndex"]) {
        a[op](function(v, i, owner, extra) {
            console.log(kind, op, arguments.length, this === recv, v === a[i], owner === a, extra);
            return true;
        }, recv);
    }
    for (const op of ["reduce", "reduceRight"]) {
        a[op](function(acc, v, i, owner, extra) {
            console.log(kind, op, arguments.length, acc, v === a[i], owner === a, extra);
            return acc + v;
        }, 0);
    }
}
[1].flatMap(function(v, i, owner) { console.log("flat", arguments.length, v, i, owner[0]); return [v]; });
Iterator.from([1]).map(function(v, i) {
    console.log("map", arguments.length, v, i); return v;
}).reduce(function(acc, v, i) { console.log("reduce", arguments.length, acc, v, i); return acc + v; }, 0);
for (const C of [Object, Map]) C.groupBy([1], function(v, i) { console.log("group", arguments.length, v, i); return v; });
for (const c of [new Map([[1, 2]]), new Set([3]), new URLSearchParams("k=v")]) {
    c.forEach(function(v, k, obj) { console.log("each", arguments.length, v, k, obj === c); });
}
const like = {join() { console.log("join", arguments.length, this === like); return "ok"; }};
console.log(Array.prototype.toString.call(like));
[{toLocaleString(a, b) { console.log("locale", arguments.length, a, b); return ""; }}].toLocaleString();
