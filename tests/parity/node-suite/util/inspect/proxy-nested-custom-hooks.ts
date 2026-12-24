import { inspect } from "node:util";

// A `[util.inspect.custom]` hook that returns its own `this` is not run again
// for that object; the hooks of the values the object holds still run. The
// same holds when the object is shown through a Proxy.
class Money {
  amount: number;
  constructor(amount: number) { this.amount = amount; }
  [inspect.custom]() { return `Money<${this.amount}>`; }
}
class Order {
  price = new Money(1);
  list = [new Money(2), { deep: new Money(3) }];
  [inspect.custom]() { return this; }
}
console.log(inspect(new Order()));
console.log(inspect(new Proxy(new Order(), {})));
console.log(inspect({ order: new Proxy(new Order(), {}) }, { depth: 4 }));
console.log(inspect(new Proxy(new Proxy(new Order(), {}), {})));
console.log([new Proxy(new Order(), {})]);

const plain: any = { price: new Money(5), [inspect.custom]() { return this; } };
console.log(inspect(new Proxy(plain, {})));
const other: any = { [inspect.custom]() { return { o: new Money(7) }; } };
console.log(inspect(new Proxy(other, {})), inspect(new Proxy({ price: new Money(8) }, {})), inspect(new Proxy(new Money(9), {})));

// The hook of a Proxy that holds a Proxy whose hook returns it.
class Outer { inner = new Proxy(new Order(), {}); [inspect.custom]() { return this; } }
console.log(inspect(new Proxy(new Outer(), {}), { depth: 5 }));

// `customInspect: false` runs none of them.
console.log(inspect(new Proxy(new Order(), {}), { customInspect: false, depth: 5 }));

// A subclass of WeakMap is asked for its hook too.
class Weak extends WeakMap<object, number> { [inspect.custom]() { return "weak hook"; } }
console.log(inspect(new Weak()), inspect(new Proxy(new Weak(), {})));
