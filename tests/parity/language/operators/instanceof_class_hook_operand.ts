// A class's own `static [Symbol.hasInstance]` gets the left operand of
// `instanceof` itself: a Proxy arrives as the Proxy, not as its target.
const target: any = {};
const proxy: any = new Proxy(target, {});
const name = (v: any): string => (v === proxy ? "proxy" : v === target ? "target" : typeof v);

class H {
  static [Symbol.hasInstance](x: any) {
    console.log("H got", name(x));
    return x === proxy;
  }
}
class Sub extends H {}
const alias: any = H;
const bound: any = H.bind(null);
console.log(proxy instanceof H, target instanceof H, (1 as any) instanceof H);
console.log(proxy instanceof Sub, target instanceof Sub);
console.log(proxy instanceof alias, proxy instanceof bound, target instanceof bound);

// A method put on the class later.
class Late {}
Object.defineProperty(Late, Symbol.hasInstance, { value: (x: any) => x === proxy });
class LateSub extends Late {}
console.log(proxy instanceof Late, target instanceof Late, proxy instanceof LateSub, target instanceof LateSub);

// A Proxy of a Proxy arrives as the outer one.
const outer: any = new Proxy(proxy, {});
class O { static [Symbol.hasInstance](x: any) { return x === outer; } }
console.log(outer instanceof O, proxy instanceof O);

// Without a method the target's prototype chain answers.
class Base {}
class Leaf extends Base {}
const leaf: any = new Proxy(new Proxy(new Leaf(), {}), {});
console.log(leaf instanceof Leaf, leaf instanceof Base, proxy instanceof Base, leaf instanceof (Base.bind(null) as any));
console.log(Function.prototype[Symbol.hasInstance].call(H, proxy), Function.prototype[Symbol.hasInstance].call(Base, leaf));
