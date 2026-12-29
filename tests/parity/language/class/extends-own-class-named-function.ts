import { Function, Function as Again } from "./fixtures/own-function-barrel.ts";
import * as all from "./fixtures/own-function-barrel.ts";

class First extends Function { own() { return "own " + this.hello(); } }
class Second extends Again { own() { return "own " + this.hello(); } }
class Third extends all.Function { own() { return "own " + this.hello(); } }

for (const [name, C] of Object.entries({ First, Second, Third })) {
  const value = new C(name);
  console.log(value.own(), value.hello(), value.size, typeof value, value instanceof Function);
}
console.log(First.make(), new Function("base").hello());
