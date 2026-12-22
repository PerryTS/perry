// A spread call to a property reference passes its base as `this`: an array
// element, a class accessor, a private accessor. A value that is not callable
// is named as the call wrote it.
const args = [1, 2];

const fns: any[] = [
  function (this: unknown, ...xs: number[]) {
    return `${this === fns} ${xs.join(",")}`;
  },
];
const index = 0;
console.log("element", fns[0](...args));
console.log("element local", fns[index](...args));
console.log("element literal", fns[0](...[3]));
console.log("element mixed", fns[0](0, ...args, 3));

class Base {
  value = 7;
  get reader() {
    return function (this: Base, ...xs: number[]) {
      return `${this?.value} ${xs.join(",")}`;
    };
  }
  get #hidden() {
    return this.reader;
  }
  get five(): any {
    return 5;
  }
  viaThis(...xs: number[]) {
    return this.reader(...xs);
  }
  viaPrivate(...xs: number[]) {
    return this.#hidden(...xs);
  }
}
class Derived extends Base {}
const base = new Base();
const derived = new Derived();
console.log("accessor", base.reader(...args));
console.log("accessor literal", base.reader(...[3]));
console.log("accessor inherited", derived.reader(...args));
console.log("accessor this", derived.viaThis(...args));
console.log("accessor private", derived.viaPrivate(...args));

const object: any = { five: 5 };
const proxy: any = new Proxy({}, {});
function message(call: () => unknown): void {
  try {
    call();
  } catch (e: any) {
    console.log(e.name, e.message);
  }
}
message(() => object.missing(...args));
message(() => object.five(...args));
message(() => proxy.missing(...args));
message(() => proxy.missing(args.push(3)));
message(() => (message as any).missing(...args));
message(() => base.five(...args));
message(() => fns[5](...args));
