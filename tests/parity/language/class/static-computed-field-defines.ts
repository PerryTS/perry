// A static field with a computed name is defined on the class (ECMA-262
// 15.7.14, DefineField). A key that a superclass has as an accessor or as a
// read-only property does not stop it. Every class here is a fresh evaluation.
const describe = (name: string, C: any, value: unknown) => {
  const d = Object.getOwnPropertyDescriptor(C, Symbol.species);
  console.log(name, C[Symbol.species] === value, d && "value" in d, d?.writable, d?.enumerable, d?.configurable);
};

function over(Base: any) {
  class Sub extends Base {
    static [Symbol.species] = Base;
  }
  return Sub;
}
for (const Base of [Promise, Map, Set, Array, ArrayBuffer, RegExp]) describe(Base.name, over(Base), Base);

function direct() {
  class Sub extends Promise<number> {
    static [Symbol.species] = Promise;
  }
  return Sub;
}
const Direct = direct();
describe("in a function", Direct, Promise);
const derived = new Direct((resolve: any) => resolve(1)).then(() => 1);
console.log(derived instanceof Direct, derived instanceof Promise);

const Expression = class extends Array<number> {
  static [Symbol.species] = Array;
};
describe("class expression", Expression, Array);
const list = new Expression();
list.push(1, 2);
console.log(list.map((x) => x) instanceof Expression, list.filter(() => true).length);

const key = Symbol("key");
const text: string = ["te", "xt"].join("");
function inherited() {
  class Base {
    static set [key](_value: any) {
      console.log("the setter ran");
    }
    static get [text]() {
      return "getter";
    }
  }
  class Sub extends Base {
    static [key] = 1;
    static [text] = 2;
    static ["name"] = "named";
  }
  return Sub as any;
}
const Sub = inherited();
console.log(Sub[key], Sub[text], Sub.name, Object.keys(Sub).join());
const Again = inherited();
console.log(Again === Sub, Again[key], Again[text]);

function twice() {
  class C {
    static [text] = 1;
    static [text] = 2;
  }
  return C as any;
}
console.log(twice()[text]);

for (const name of ["prototype", "prototypes"]) {
  try {
    const C: any = class {
      static [name] = 1;
    };
    console.log(name, C[name]);
  } catch (e: any) {
    console.log(name, e.name, e.message);
  }
}
