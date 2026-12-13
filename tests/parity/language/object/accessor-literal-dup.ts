// Duplicate keys in an accessor literal: the last definition wins, the
// first position stays.
const dataAfter = { a: 1, get k() { return "get"; }, b: 2, k: "data" } as any;
console.log(Object.keys(dataAfter).join(","), dataAfter.k);
const d1 = Object.getOwnPropertyDescriptor(dataAfter, "k")!;
console.log(d1.value, d1.writable, d1.enumerable, d1.configurable, "get" in d1);

const accessorAfter = { k: "data", a: 1, get k() { return "get"; }, b: 2 } as any;
console.log(Object.keys(accessorAfter).join(","), accessorAfter.k);
const d2 = Object.getOwnPropertyDescriptor(accessorAfter, "k")!;
console.log(typeof d2.get, d2.set, d2.enumerable, d2.configurable, "value" in d2);

const twoGetters = { get k() { return 1; }, a: 0, get k() { return 2; } } as any;
console.log(Object.keys(twoGetters).join(","), twoGetters.k);

const dataTwice = { a: 1, get g() { return this.a; }, a: 5 } as any;
console.log(Object.keys(dataTwice).join(","), dataTwice.a, dataTwice.g);

// A setter followed by a data key of the same name drops the setter.
let seen = 0;
const setThenData = { set k(v: number) { seen = v; }, k: 3 } as any;
setThenData.k = 8;
console.log(setThenData.k, seen);
