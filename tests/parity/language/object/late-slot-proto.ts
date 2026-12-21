// R-LATE-SLOTS: an absent late key reads through the prototype chain
// (`toString` on Object.prototype); a delete of the own key shows it again.
const dict: any = {};
function make(id: number) { dict[id] = { h: id }; }
function addOwn(o: any) { o.toString = function (this: any) { return "own" + this.h; }; }
function dropOwn(o: any) { delete o.toString; }
function read(o: any) { return o.toString === Object.prototype.toString ? "proto" : o.toString(); }
make(1); make(2);
const a = dict[1], b = dict[2];
console.log(read(a), read(b), "toString" in a, a.hasOwnProperty("toString"), String(a));
addOwn(a);
console.log(read(a), read(b), "toString" in a, a.hasOwnProperty("toString"), String(a), Object.keys(a).join(","));
dropOwn(a);
console.log(read(a), read(b), "toString" in a, a.hasOwnProperty("toString"), String(a), Object.keys(a).join(","));
addOwn(b);
let s = "";
for (let r = 0; r < 3; r++) s += read(a) + read(b);
console.log(s, JSON.stringify(a), JSON.stringify(b));
