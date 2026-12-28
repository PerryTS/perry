// A method call on a promise whose type the compiler does not know reads the
// member like any other property and calls what it finds.
const pick = (x: any): any => x;
const message = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};

// An own member that is no function is found, and it is not callable.
for (const name of ["then", "catch", "finally", "status"]) {
  const p = pick(Promise.resolve(1));
  p[name] = 1;
  console.log(name, message(() => p[name](() => 2)));
}
const own = pick(Promise.resolve(1));
own.then = 1;
console.log(message(() => own.then(() => 2)));
const bare = pick(Promise.resolve(1));
console.log(message(() => bare.missing()));

// An own function, a getter and the arguments each sees.
const patched = pick(Promise.resolve(1));
patched.then = function (this: any, ...args: any[]) {
  return `${this === patched} ${args.length}`;
};
console.log(patched.then(1, 2, 3));
let reads = 0;
const accessor = pick(Promise.resolve(1));
Object.defineProperty(accessor, "finally", {
  get() {
    reads++;
    return () => "got";
  },
});
console.log(accessor.finally(), reads);

// `catch` and `finally` call the receiver's own `then`.
patched.catch(1);
console.log(patched.catch(() => 0), patched.finally(() => 0));

// `then` reads `constructor` once and derives from its species.
let constructors = 0;
class Derived extends Promise<any> {}
const species = pick(Promise.resolve(1));
Object.defineProperty(species, "constructor", {
  get() {
    constructors++;
    return { [Symbol.species]: Derived };
  },
});
console.log(species.then(() => 2) instanceof Derived, constructors);
console.log(message(() => {
  const p = pick(Promise.resolve(1));
  p.constructor = 1;
  return p.then(() => 2);
}).split(":")[0]);

// A prototype of its own, and the members of %Object.prototype%.
const relinked = pick(Promise.resolve(1));
Object.setPrototypeOf(relinked, { then: () => "relinked", __proto__: Promise.prototype });
const none: any[] = [];
const then = pick("then");
console.log(relinked.then(), relinked.then(...none), relinked[then](), relinked.then(pick(() => 0)()));
const plain = pick(Promise.resolve(1));
console.log(plain.toString(), plain.hasOwnProperty("then"), plain.valueOf() === plain, plain.toLocaleString());

// A subclass, with and without an override.
class Loud extends Promise<any> {
  then(a?: any, b?: any): any {
    console.log("Loud.then");
    return super.then(a, b);
  }
  shout() {
    return "shout";
  }
}
const loud = pick(Loud.resolve(3));
console.log(loud.shout(), loud.then((v: number) => v) instanceof Loud);

// The arguments are optional, and the reactions run in order.
const order: string[] = [];
const p = pick(Promise.resolve("v"));
p.then();
p.then((v: string) => order.push(`then ${v}`));
p.finally(() => order.push("finally"));
pick(Promise.reject(new Error("no"))).catch((e: Error) => order.push(`catch ${e.message}`));
setTimeout(() => console.log(order.join(", ")), 0);
