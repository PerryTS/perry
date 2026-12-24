// The rule of import_name_shadowed_native.ts for imports of the program's own
// files, whose classes and functions codegen knows by the import's name.
import { Dep, depFn } from "./fixtures/import_name_shadowed_helper.ts";
import * as ns from "./fixtures/import_name_shadowed_helper.ts";

const keys = (v: any) => JSON.stringify(Object.keys(v));
const Imported = Dep;
const importIsBack = (where: string) => {
  class Sub extends Dep {}
  const d: any = new Dep();
  console.log("after", where, keys(d), Dep.tag(), d instanceof Dep, d instanceof Imported, keys(new Sub()), depFn(), ns.depFn());
};
class Arg {
  arg = 1;
  static tag() {
    return "arg-static";
  }
}

{
  class Dep {
    inner = 1;
    static tag() {
      return "inner-static";
    }
  }
  class Sub extends Dep {
    s = 1;
  }
  const d: any = new Dep();
  console.log("class", keys(d), Dep.tag(), typeof Dep, d instanceof Dep, d instanceof Imported);
  console.log(keys(new Sub()), Sub.tag(), keys(new ({ Dep }).Dep()));
}
console.log(keys(new Dep()), Dep.tag(), depFn(), ns.depFn(), new Dep() instanceof Imported);
importIsBack("class");

{
  const Dep = class {
    ce = 1;
    static tag() {
      return "expression-static";
    }
  };
  class Sub extends Dep {}
  console.log("class expression", keys(new Dep()), Dep.tag(), new Dep() instanceof Dep, keys(new Sub()));
}
console.log(keys(new Dep()), Dep.tag(), depFn(), ns.depFn(), new Dep() instanceof Imported);
importIsBack("class expression");

const named = class Dep {
  ne = 1;
  static mk() {
    return new Dep();
  }
};
console.log("named class expression", keys(named.mk()));
console.log(keys(new Dep()), Dep.tag(), depFn(), ns.depFn(), new Dep() instanceof Imported);
importIsBack("named class expression");

{
  function depFn() {
    return "inner-fn";
  }
  function Dep(this: any) {
    this.f = 1;
  }
  class ns {
    static depFn() {
      return "class ns";
    }
  }
  console.log("function", depFn(), keys(new (Dep as any)()), ns.depFn());
}
console.log(keys(new Dep()), Dep.tag(), depFn(), ns.depFn(), new Dep() instanceof Imported);
importIsBack("function");

function parameter(Dep: any) {
  class Sub extends Dep {}
  const x = new Dep();
  return keys(x) + (x instanceof Dep) + Dep.tag() + keys(new Sub());
}
console.log("parameter", parameter(Arg));
try {
  throw Arg;
} catch (Dep: any) {
  console.log("catch", keys(new Dep()), Dep.tag(), new Dep() instanceof Dep);
}
console.log(keys(new Dep()), Dep.tag(), depFn(), ns.depFn(), new Dep() instanceof Imported);
importIsBack("parameter and catch");
