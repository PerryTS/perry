declare function host_map(items: number[], fn: (n: number, i: number) => number): string;
declare function host_shape(fn: (a: number, b: number) => unknown): string;
declare function host_same(a: unknown, b: unknown): boolean;
declare function host_echo(value: unknown): any;
declare function host_props(value: unknown): string;
declare function host_catch(fn: () => unknown): string;
declare function host_call(fn: () => unknown): unknown;
declare function host_throws(kind: string): void;
declare function host_keep(name: string, fn: (...args: any[]) => unknown): void;
declare function host_run(name: string, arg: unknown): unknown;

// Synchronous: the page calls the program's function inside the import.
console.log(host_map([1, 2, 3], (n, i) => n * 10 + i));

// `length`, and `this` from the page's call.
console.log(host_shape(function (this: unknown, a: number, b: number) { return this; }));

// One closure is one function on the page, and comes back as itself.
const add = (a: number) => a + 1;
console.log(host_same(add, add), host_echo(add) === add, host_echo(add)(41));

// Inside objects and arrays; a string with the marker survives.
console.log(host_props({ label: "x", onClick: () => "clicked", nested: { f: () => 1 }, list: [() => 2], text: "\uFDD0mark" }));

// Exceptions: an Error keeps its class, any other value is thrown as itself,
// and an error a page call raised inside the callback reaches the page again.
console.log(host_catch(() => { throw new RangeError("bad range"); }));
console.log(host_catch(() => { throw { code: 7 }; }));
console.log(host_catch(() => host_throws("type")));

// A result or a thrown value the page cannot get a copy of.
const cycle: any = {};
cycle.self = cycle;
console.log(host_catch(() => cycle));
console.log(host_catch(() => { throw cycle; }));
console.log(host_catch(() => ({ toJSON() { throw new RangeError("no copy"); } })));
try {
    host_call(() => { throw new TypeError("through the page"); });
} catch (e: any) {
    console.log("caught", e instanceof TypeError, e.message);
}

// A closure that keeps state, called by the page later.
let count = 0;
host_keep("inc", (by: number) => (count += by));
console.log("count", host_run("inc", 2), host_run("inc", 3), count);
console.log("main done");
