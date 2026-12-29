// `super()` called in an arrow function initializes the fields that read `super`,
// next to a captured argument of the constructor.
class Base {
  get five(): any {
    return 5;
  }
  get key(): any {
    return "named";
  }
  get made(): any {
    return class {
      z = 6;
    };
  }
}

class Late extends Base {
  x: any = super.five;
  given: any;
  constructor(value: any) {
    const go = () => {
      const kept = value;
      super();
      this.given = kept;
    };
    go();
  }
}

const inner = (value: any) =>
  class extends Base {
    heritage = () => {
      class C extends (super.made as any) {}
      return [(new C() as any).z, value];
    };
    computed = () => {
      class C {
        [super.key]() {
          return 7;
        }
      }
      return [(new C() as any).named(), value];
    };
  };

for (const value of [2.5, "text", { a: 1 }]) {
  const late = new Late(value);
  console.log(late.x, late.given);
  const made: any = new (inner(value) as any)();
  console.log(made.heritage(), made.computed());
}
