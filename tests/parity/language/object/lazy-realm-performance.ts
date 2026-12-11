// Lazy realm step 3: Performance is a lazy family. `globalThis.performance` is
// node's replaceable accessor; the singleton, Performance.prototype and
// EventTarget.prototype are born at its first read. Observed every way,
// before and after that read.
const g: any = globalThis;
const d: any = Object.getOwnPropertyDescriptor(g, "performance");
console.log("desc", typeof d.get, typeof d.set, d.get.name, d.set.name, d.get.length, d.set.length);
console.log("attrs", d.enumerable, d.configurable, "value" in d, "writable" in d);
console.log("global", "performance" in g, Object.prototype.hasOwnProperty.call(g, "performance"), Object.keys(g).includes("performance"));
console.log("names", Object.getOwnPropertyNames(g).includes("performance"), Reflect.ownKeys(g).includes("performance"));
console.log("ctor", typeof Performance, Object.getPrototypeOf(Performance) === EventTarget, Performance.name, Performance.length);
console.log("ctor own", Object.prototype.hasOwnProperty.call(Performance, "prototype"), typeof Performance.prototype);
// First reads: named, computed, through the getter.
const p1 = performance;
const p2 = g["perf" + "ormance"];
const p3 = d.get.call(undefined);
const p4 = Reflect.get(g, "performance");
console.log("identity", p1 === p2, p2 === p3, p3 === p4, typeof p1, typeof p1.now());
console.log("chain", Object.getPrototypeOf(p1) === Performance.prototype, Object.getPrototypeOf(Performance.prototype) === EventTarget.prototype, Object.getPrototypeOf(EventTarget.prototype) === Object.prototype);
console.log("instanceof", p1 instanceof Performance, p1 instanceof EventTarget, p1 instanceof Object);
console.log("own", Object.getOwnPropertyNames(p1).length, Object.keys(p1).length);
console.log("proto", Object.prototype.hasOwnProperty.call(Performance.prototype, "now"), typeof Performance.prototype.now, p1["n" + "ow"] === Performance.prototype.now);
console.log("tag", Object.prototype.toString.call(p1), Performance.prototype.constructor === Performance);
console.log("event", typeof p1.addEventListener, typeof p1.dispatchEvent, p1.addEventListener === EventTarget.prototype.addEventListener);
console.log("mark", typeof p1.mark, typeof p1.measure, typeof p1.timeOrigin);
const d2: any = Object.getOwnPropertyDescriptor(g, "performance");
console.log("desc after", d2.get === d.get, d2.set === d.set, d2.enumerable, d2.configurable);
// Replaceable: the setter stores into the pair's shared state (node), the
// property stays the accessor.
g.performance = 5;
const d3: any = Object.getOwnPropertyDescriptor(g, "performance");
console.log("replaced", "get" in d3, d3.get === d.get, g.performance, performance === (5 as any));
d.set.call(undefined, 1);
console.log("setter undefined this", g.performance);
const o: any = {};
d.set.call(o, 7);
console.log("setter other", Object.getOwnPropertyDescriptor(o, "performance") === undefined, g.performance, d.get.call(null));
