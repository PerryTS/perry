// A class imported with `import type` has methods named like Array's. The
// annotation is no proof of what the receiver is: each call below runs the
// method the value really has, whatever the binding's type says.
import type { Stack, Rows } from "./fixtures/type_only_stack.ts";
import { type LoudStack } from "./fixtures/type_only_stack.ts";
import { Stack as RealStack, LoudStack as RealLoud, EarlyStack } from "./fixtures/type_only_stack.ts";

function show(label: string, f: () => unknown): void {
  try {
    const v = f();
    console.log(label, v !== null && typeof v === "object" && "id" in v ? "id " + (v as Stack).id : v);
  } catch (e) {
    const { name, message } = e as Error;
    console.log(label, "threw", name, message.endsWith(" is not a function") ? "not a function" : message);
  }
}

function pop(s: Stack): unknown {
  return s.pop();
}
function popMaybe(s: Stack | null): unknown {
  return s!.pop();
}
function popLoud(s: LoudStack): unknown {
  return s.pop();
}
function depth(s: Stack): number {
  let n = 0;
  for (let node: Stack | null = s; node; node = node.pop()) n++;
  return n;
}

const root: Stack = new RealStack(null, 1);
const two = root.push(2);
const three = two.push(3);

show("pop", () => pop(three));
show("pop root", () => pop(root));
show("depth", () => depth(three));

function others(s: Stack): void {
  show("push", () => s.push(9));
  show("shift", () => s.shift());
  show("unshift", () => s.unshift(4));
  show("indexOf", () => s.indexOf(5));
  show("join", () => s.join("/"));
  show("reverse", () => s.reverse());
  const ids: number[] = [];
  show("forEach", () => s.forEach((id) => ids.push(id)));
  console.log("ids", ids);
}
others(three);

// A reassigned, captured binding.
let current: Stack = three;
const step = () => {
  current = current.pop()!;
  return current;
};
show("captured 1", step);
show("captured 2", step);
show("captured null", () => {
  step();
  return step();
});

// A subclass with its own method, and an instance still under construction.
show("subclass", () => popLoud(new RealLoud(two, 4)));
show("subclass as base", () => pop(new RealLoud(two, 5)));
const early = new EarlyStack((s) => "early pop " + s.pop() + " id " + s.id);
console.log(early.seen);
show("finished", () => pop(early));

// Nullish and foreign receivers behind the annotation.
show("null", () => popMaybe(null));
show("undefined", () => popMaybe(undefined as unknown as Stack));
show("array", () => pop([10, 20, 30] as unknown as Stack));
show("empty array", () => pop([] as unknown as Stack));
show("typed array", () => pop(new Uint8Array([1, 2]) as unknown as Stack));
show("string", () => pop("text" as unknown as Stack));
show("number", () => pop(5 as unknown as Stack));
show("array subclass", () => pop(new (class extends Array<number> {})(1, 2, 3) as unknown as Stack));
show("array-like", () =>
  pop({ length: 2, 0: "a", 1: "b", pop: Array.prototype.pop } as unknown as Stack));
show("parsed", () => pop(JSON.parse('{"parent":null,"id":6}') as Stack));
show("parsed array", () => pop(JSON.parse("[6,7]") as Stack));
show("own closure", () => pop({ pop: () => "closure" } as unknown as Stack));
show("no method", () => pop({ pop: 1 } as unknown as Stack));
show("proxy", () =>
  pop(
    new Proxy(three, {
      get(t, k, r) {
        console.log("get", String(k));
        return Reflect.get(t, k, r);
      },
    }),
  ));

// An imported alias of an array type keeps the Array methods.
function rows(r: Rows): void {
  r.push(4);
  console.log(r.pop(), r.length, r.shift(), r.unshift(0), r.indexOf(3), r.join("-"));
  r.forEach((v, i) => console.log(i, v));
}
rows([1, 2, 3]);
