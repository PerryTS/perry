// A program that writes the global binding before the class declaration:
// the heritage must be the written value, not the realm's %Error%.
class Fake {
  tag: string;
  constructor(m: string) {
    this.tag = "fake:" + m;
  }
}
(globalThis as any).Error = Fake;
class E extends Error {}
const e: any = new E("x");
console.log(Object.getPrototypeOf(E) === Fake, e instanceof Fake, e.tag);
console.log(Object.getPrototypeOf(E.prototype) === Fake.prototype);
