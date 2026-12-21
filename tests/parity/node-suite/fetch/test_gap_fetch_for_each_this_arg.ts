// FormData and Headers forEach call the callback with the second argument as
// `this`, on a typed receiver too; a missing callback throws a TypeError.
class Box { seen: string[] = []; }
const box = new Box();
const fd = new FormData();
fd.append("a", "1");
fd.append("b", "2");
fd.forEach(function (this: Box, value: any, name: string) { this.seen.push(name + "=" + value); }, box);
console.log(box.seen.join(","));
const h = new Headers({ x: "1", y: "2" });
const hbox = new Box();
h.forEach(function (this: Box, value: string, name: string) { this.seen.push(name + ":" + value); }, hbox);
console.log(hbox.seen.join(","));
let order = "";
const other = new Box();
fd.forEach(function (this: any) { order += this === other ? "b" : "x"; }, (order += "arg,", other));
console.log(order);
try { (fd as any).forEach(); console.log("no throw"); } catch (e: any) { console.log(e instanceof TypeError); }
try { (h as any).forEach(); console.log("no throw"); } catch (e: any) { console.log(e instanceof TypeError); }
