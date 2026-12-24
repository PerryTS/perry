// Past `depth` an object shows as its class name; one without an entry prints
// as at any depth.
import { inspect } from "node:util";

class Model { id = 1; }
class Child extends Model {}
class Empty {}
class Hooked { x = 1; [inspect.custom]() { return "hook"; } }
class Failure extends Error { code = 1; }
const show = (label: string, value: any, depth = 0) => console.log(label, inspect({ value }, { depth }));

show("class", new Model());
show("subclass", new Child());
show("empty class", new Empty());
show("anonymous", new (class { k = 1; })());
show("hook", new Hooked());
show("error", new Failure("m"));
const bare = Object.create(null);
show("empty null prototype", bare);
bare.x = 1;
show("null prototype", bare);
show("plain", { a: 1 });
show("empty", {});
show("symbol key", { [Symbol("s")]: 1 });
show("hidden key", Object.defineProperty({}, "h", { value: 1 }));
show("accessor", { get g() { return 1; } });
show("index keys", { 0: "a" });
show("arguments", (function (..._items: any[]) { return arguments; })(1, 2));
show("process.env", process.env);
show("boxed", Object(1));
show("boxed with a key", Object.assign(Object(1), { a: 1 }));

console.log(inspect({ a: { model: new Model() } }, { depth: 1 }));
console.log(inspect([new Model(), { m: new Model() }], { depth: 0 }));
console.log(inspect({ a: { b: { c: new Model(), d: {}, e: new Empty() } } }));
console.log({ a: { b: { c: new Model() } } });
console.log(inspect(new Map([["m", new Model()]]), { depth: 0 }));
