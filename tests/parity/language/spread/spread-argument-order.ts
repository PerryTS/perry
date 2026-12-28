// A spread is iterated before the argument after it is evaluated. An argument
// that runs no code can still have an effect: when the iteration throws, a
// counter must not have moved, and `this` must not have thrown first.
// The counters are plain locals. One that a closure captures is never
// evaluated early, so it would not show the order.
function two(a?: any, b?: any): string {
  return `${String(a)}|${String(b)}`;
}
function* failing(): Generator<number> {
  yield 1;
  throw new RangeError("stop");
}
const stepping = (next: () => any) => (): any => ({ [Symbol.iterator]: () => ({ next }) });
// Every step of the iteration that can throw, and one source that does not.
const sources: [string, () => any][] = [
  ["array", () => [1]],
  ["number", () => 5],
  ["iterator is no function", () => ({ [Symbol.iterator]: 1 })],
  ["throwing", failing],
  ["next throws", stepping(() => { throw new RangeError("next"); })],
  ["result is no object", stepping(() => 1)],
  ["done throws", stepping(() => ({ get done(): boolean { throw new RangeError("done"); } }))],
  ["value throws", stepping(() => ({ done: false, get value(): any { throw new RangeError("value"); } }))],
];
function declaration(source: any): string {
  let i = 0;
  let result: string;
  try {
    result = (two as any)(...source, i++);
  } catch (e) {
    result = (e as Error).name;
  }
  return `${result} ${i}`;
}
function afterPrefix(source: any): string {
  let i = 0;
  let result: string;
  try {
    result = (two as any)(0, ...source, ++i);
  } catch (e) {
    result = (e as Error).name;
  }
  return `${result} ${i}`;
}
function nested(source: any): string {
  let i = 0;
  let result: string;
  try {
    result = (two as any)(...source, [i++, i++]);
  } catch (e) {
    result = (e as Error).name;
  }
  return `${result} ${i}`;
}
class C {
  m(a?: any, b?: any): string {
    return two(a, b);
  }
}
function method(source: any): string {
  const c = new C();
  let i = 0;
  let result: string;
  try {
    result = (c as any).m(...source, i++);
  } catch (e) {
    result = (e as Error).name;
  }
  return `${result} ${i}`;
}
function alias(source: any): string {
  const h: any = two;
  let i = 0;
  let result: string;
  try {
    result = h(...source, i++);
  } catch (e) {
    result = (e as Error).name;
  }
  return `${result} ${i}`;
}
function arrow(source: any): string {
  const g: any = (a?: any, b?: any): string => two(b, a);
  let i = 0;
  let result: string;
  try {
    result = g(...source, i++);
  } catch (e) {
    result = (e as Error).name;
  }
  return `${result} ${i}`;
}
// The receiver's method decides the route after the source is accepted: a body
// that reads its parameters directly, one that takes a list, or an own function.
// `i++` runs once on each.
class Listed {
  m(...all: any[]): string {
    return `${all.length}: ${all.join()}`;
  }
}
const targets: [string, any][] = [
  ["parameters", new C()],
  ["rest", new Listed()],
  ["own function", { m: two }],
];
function once(target: any, source: any): string {
  let i = 0;
  const result = target.m(...source, i++, { i });
  return `${result} ${i}`;
}
class Base {}
class Derived extends Base {
  first: string;
  constructor(source: any) {
    let first = "none";
    try {
      (two as any)(...source, this);
    } catch (e) {
      first = (e as Error).name;
    }
    super();
    this.first = first;
  }
}
for (const [name, make] of sources) {
  console.log(name, "declaration", declaration(make()));
  console.log(name, "after a prefix", afterPrefix(make()));
  console.log(name, "nested", nested(make()));
  console.log(name, "method", method(make()));
  console.log(name, "alias", alias(make()));
  console.log(name, "arrow", arrow(make()));
  console.log(name, "this before super", new Derived(make()).first);
}
for (const [name, target] of targets) {
  console.log("once", name, once(target, [1]), once(target, new Set([1, 2])));
}
export {};
