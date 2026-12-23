// A `Symbol.hasInstance` hook may ask the original,
// `Function.prototype[Symbol.hasInstance]`, about its own constructor. That is
// OrdinaryHasInstance: it walks the prototype chain and asks no hook.
// readable-stream 3 defines `Writable` this way.
const original: any = (Function.prototype as any)[Symbol.hasInstance];
let calls = 0;
function show(name: string, f: () => unknown): void {
  calls = 0;
  try {
    console.log(name, f(), "hook calls:", calls);
  } catch (e: any) {
    console.log(name, e.name, e.message);
  }
}

function hook(this: any, value: any): boolean {
  if (++calls > 10) throw new Error("recursion");
  if (original.call(this, value)) return true;
  if (this !== Writable) return false;
  return !!(value && value.writableState);
}
function Writable(this: any, state?: unknown) {
  if (!original.call(Writable, this)) return new (Writable as any)(state);
  this.writableState = state;
}
Object.defineProperty(Writable, Symbol.hasInstance, { value: hook });
function Transport(this: any) {}
Transport.prototype = Object.create(Writable.prototype, { constructor: { value: Transport } });
class Stream extends (Transport as any) {}

show("instance", () => new (Writable as any)(1) instanceof Writable);
show("without new", () => (Writable as any)(2).writableState);
show("by state", () => ({ writableState: 1 }) instanceof (Writable as any));
show("no state", () => ({}) instanceof (Writable as any));
show("primitive", () => (5 as any) instanceof (Writable as any));
show("inherits", () => new (Transport as any)() instanceof Writable);
show("class", () => new Stream() instanceof (Writable as any));
show("original, state only", () => original.call(Writable, { writableState: 1 }));
show("original, class", () => original.call(Writable, new Stream()));

class Declared {
  static [Symbol.hasInstance](value: any): boolean {
    if (++calls > 10) throw new Error("recursion");
    return value === 7 || original.call(this, value);
  }
}
class Sub extends Declared {}
show("declared", () => new Declared() instanceof Declared);
show("declared 7", () => (7 as any) instanceof Declared);
show("declared other", () => ({}) instanceof Declared);
show("sub", () => new Sub() instanceof Sub);
show("sub, base instance", () => new Declared() instanceof Sub);
show("original, declared 7", () => original.call(Declared, 7));

const Expression: any = class {
  static [Symbol.hasInstance](value: any): boolean {
    if (++calls > 10) throw new Error("recursion");
    return super[Symbol.hasInstance](value);
  }
};
show("expression", () => new Expression() instanceof Expression);
show("expression other", () => ({}) instanceof Expression);

// The hook of one constructor asks the original about another, whose own hook
// stays out of it; `super` reaches the hook of the parent class.
class Asking {
  static [Symbol.hasInstance](value: any): boolean {
    calls++;
    return original.call(Writable, value);
  }
}
show("other", () => new (Writable as any)(1) instanceof (Asking as any));
show("other, state only", () => ({ writableState: 1 }) instanceof (Asking as any));
show("other, own instance", () => new Asking() instanceof Asking);
class ViaSuper extends Declared {
  static [Symbol.hasInstance](value: any): boolean {
    if (++calls > 10) throw new Error("recursion");
    return super[Symbol.hasInstance](value);
  }
}
show("super", () => new ViaSuper() instanceof ViaSuper);
show("super 7", () => (7 as any) instanceof ViaSuper);
show("super, base instance", () => new Declared() instanceof ViaSuper);

class List extends Array {}
Object.defineProperty(List, Symbol.hasInstance, { value: hook });
show("native subclass", () => new List() instanceof List);
show("native subclass, array", () => ([] as any) instanceof List);

// A bound function's original is `instanceof` on its target, hook included.
const bound = (Writable as any).bind(null);
show("bound", () => original.call(bound, { writableState: 1 }));
show("not callable", () => original.call({}, {}));
