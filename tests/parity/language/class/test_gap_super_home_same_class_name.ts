// Two classes of one name in two functions: `super[key]` in a static block
// starts at the parent of the class that runs.
class P { static x = "p"; }
class Q { static x = "q"; }

function f(key: string): string {
  let r = "";
  class A extends P {
    static {
      r = super[key];
    }
  }
  return r;
}

function g(key: string): string {
  let r = "";
  class A extends Q {
    static {
      r = super[key];
    }
  }
  return r;
}

console.log(f("x"), g("x"), f("x"), g("x"));
console.log(typeof A);
