class LoggedSet extends Set {
    add(v) { console.log("add", arguments.length, v); return super.add(v); }
}
class LoggedMap extends Map {
    set(k, v) { console.log("set", arguments.length, k, v); return super.set(k, v); }
}
new LoggedSet([3]);
new LoggedMap([[1, 2]]);
function Result(n) { console.log("construct", arguments.length, n); }
const receiver = {};
Array.from.call(Result, [1], function(x, index) {
    console.log("mapper", arguments.length, this === receiver, x, index);
    return x;
}, receiver);
Array.from.call(Result, {0: 2, length: 1});
Array.of.call(Result, 1, () => { console.log("unexpected mapper"); });
class A extends Array {
    static get [Symbol.species]() { return Result; }
}
new A(1, 2).map(x => x);
class Bytes extends Uint8Array {
    static get [Symbol.species]() {
        return function(...args) {
            console.log("typed", args.length, typeof args[0], args[1], args[2]);
            return new Uint8Array(...args);
        };
    }
}
const bytes = new Bytes([1, 2]);
bytes.map(x => x);
bytes.slice(0);
bytes.subarray(1);
new Bytes(new ArrayBuffer(4, {maxByteLength: 8})).subarray(1);
