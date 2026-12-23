// A closure called before the block's class declaration runs reads that class
// in its dead zone, whether the hidden outer binding is an import or a class.
import { EventEmitter as Native } from "node:events";
import { Dep } from "./import_name_shadowed_helper.ts";
class Outer {
  outer = 1;
}
const attempt = (name: string, make: () => any) => {
  try {
    console.log(name, Object.keys(make()).join());
  } catch (e: any) {
    console.log(name, e.name, e.message);
  }
};

{
  const make = () => new Native();
  attempt("native import", make);
  class Native {
    inner = 1;
  }
  attempt("native import", make);
}
{
  const make = () => new Dep();
  attempt("source import", make);
  class Dep {
    inner = 1;
  }
  attempt("source import", make);
}
{
  attempt("hoisted function", make);
  class Outer {
    inner = 1;
  }
  attempt("hoisted function", make);
  function make() {
    return new Outer();
  }
}
{
  // The nearest class is not the one in its dead zone.
  const make = () => {
    class Outer {
      nearest = 1;
    }
    return new Outer();
  };
  const read = () => Outer;
  attempt("nearer class", make);
  attempt("read", read);
  class Outer {
    inner = 1;
  }
}
function body(value: number) {
  const make = () => new Outer();
  attempt("function body", make);
  class Outer {
    inner = value;
  }
  attempt("function body", make);
}
body(1);
body(2);
for (let i = 0; i < 2; i++) {
  const make = () => new Outer();
  attempt("loop", make);
  class Outer {
    inner = i;
  }
  attempt("loop", make);
}
attempt("after", () => new Native());
attempt("after", () => new Outer());
