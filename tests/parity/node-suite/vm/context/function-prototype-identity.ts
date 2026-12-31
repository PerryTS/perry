import * as vm from "node:vm";

// A function linked to a context's Function.prototype changes itself alone.
const untouched: any = () => {};
const linked: any = () => 1;
const read = (o: any, k: string) => o[k];
const context: any = vm.createContext({});
const other: any = vm.runInContext("Function.prototype", context);
const show = (label: string, f: any) =>
  console.log(
    label,
    read(f, "constructor") === Function,
    read(f, "constructor") === other.constructor,
    Object.getPrototypeOf(f) === Function.prototype,
    Object.getPrototypeOf(f) === other,
  );
show("untouched before:", untouched);
Object.setPrototypeOf(linked, other);
show("untouched:", untouched);
show("linked:", linked);
show("later:", () => 2);
show("class:", class {});
console.log(linked(), linked.call(null), linked.bind(null)());
