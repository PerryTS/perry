// The `indices` of a match (d flag) hold pairs of numbers, or undefined for a
// group that took no part, and `groups` has a null prototype.
class Box { v: any = 1; get() { return this.v; } }
const box = new Box();
const show = (what: string) => {
  console.log(what, box.get() + 1, typeof box.v);
  box.v = 1;
};
const plain: any = /(\d{4})-(\d{2})(x)?/d.exec("date: 2024-03");
box.v = plain.indices[1];
show("pair");
console.log(plain.indices[1][0] + plain.indices[1][1], plain.indices[3], plain.indices.groups, plain.indices.length);

const named = /(?<year>\d{4})-(?<month>\d{2})(?<day>-\d+)?/d;
const m: any = "x 2024-03".match(named);
box.v = m.indices.groups.year;
show("named pair");
console.log(m.indices.groups.day, Object.getPrototypeOf(m.indices.groups), m.indices.groups.toString);

for (const each of "a 2024-03 b 2025-04".matchAll(new RegExp(named.source, "dg")) as any) box.v = each.indices.groups.month;
show("matchAll");

const flags = ["d", "y"].join("");
const sticky: any = new RegExp("(o)", flags).exec("o");
box.v = sticky.indices[0];
show("computed flags");
console.log((/o/.exec("o") as any).indices);
