declare function host_object(): any;
declare function host_class(): any;
declare function host_map(): any;

const o = host_object();
console.log(o.name, o["na" + "me"], o.inner.depth, o.items[1], o.items.length, o.nothing);
console.log("name" in o, "nothing" in o, typeof o, typeof o.greet, typeof o.items);
console.log(o.greet("x"), o.greet.call(o, "y"), o.greet.bind(o)("z"));
const greet = o.greet;
console.log(greet.apply(o, ["w"]));
console.log(o.each((n: number) => n * 2).join(","), o.twice((s: string) => s + "!", "hi"));
o.local = 7;
console.log(o.local, "local" in o, o.local === 7, String(o), JSON.stringify(o.inner));
try {
    o.fail("broken");
} catch (error: any) {
    console.log(error instanceof RangeError, error.message);
}
try {
    o.nothing();
} catch (error: any) {
    console.log(error instanceof TypeError);
}
const Point = host_class();
const p = new Point(2, 3);
console.log(p.x, p.y, p.sum());
let total = 0;
for (const n of o.items) total += n;
const [first, ...rest] = o.items;
console.log(total, first, rest.length, [...o.items].join("+"));
for (const [key, value] of host_map()) console.log(key, value);
console.log(o.self === o, o.self.self.name);
