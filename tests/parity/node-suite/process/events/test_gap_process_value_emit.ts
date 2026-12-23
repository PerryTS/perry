// `emit` on the process object reached as a value brings its arguments to
// the listeners, however the method is named; the same for a computed key on
// other emitters.
import cluster from "node:cluster";
import http from "node:http";

const add = (total: { n: number }) => (k: any) => {
  if (k) total.n += k;
  else total.n = -1;
};

const p = process as any;

const direct = { n: 0 };
p.on("direct", add(direct));
p.emit("direct", 7);
console.log("alias", direct.n);

let seen: any;
p.on("object", (o: any) => {
  seen = o;
});
p.emit("object", { n: 4 });
console.log("object", seen ? seen.n : "nothing");

const once = { n: 0 };
p.once("once", add(once));
console.log("once", p.emit("once", 7), p.emit("once", 9), once.n);

const field: any = { p: process };
const held = { n: 0 };
field.p.on("field", add(held));
field.p.emit("field", 7);
console.log("field", held.n);

const order: string[] = [];
p.addListener("order", (a: any, b: any) => order.push(`second ${a} ${b}`));
p.prependListener("order", (a: any, b: any) => order.push(`first ${a} ${b}`));
p.emit("order", "x", 5);
p.emit("order");
console.log(order.join(", "));

const values = { n: 0 };
p.on("values", add(values));
p.emit.apply(p, ["values", 1]);
p.emit.call(p, "values", 2);
p.emit.bind(p)("values", 4);
Reflect.apply(p.emit, p, ["values", 8]);
p.emit(...["values", 16]);
console.log("values", values.n);

const emitKey: any = ["em", "it"].join("");
const onKey: any = ["o", "n"].join("");
for (const [name, emitter] of [
  ["process", process],
  ["server", http.createServer()],
  ["cluster", cluster],
] as [string, any][]) {
  const total = { n: 0 };
  emitter[onKey]("computed", add(total));
  emitter[emitKey]("computed", 7);
  console.log("computed", name, total.n);
}

const server: any = http.createServer();
let registered = 0;
server[onKey]("again", (k: any) => {
  if (k) registered += k;
  else registered = -1;
});
server.emit("again", 7);
console.log("computed registration", registered);

console.log("emit" in process, typeof p.emit);

const original = p.emit;
let intercepted = 0;
p.emit = function (name: any, ...rest: any[]) {
  intercepted++;
  return original.call(p, name, ...rest);
};
p.emit("direct", 3);
p.emit = original;
console.log("replaced", intercepted, direct.n);
