// A context has its own Map and Set, also in a program that names neither.
import { createContext, isContext, runInContext, runInNewContext } from "node:vm";
const context = createContext({ value: 4 });
console.log(isContext(context), runInContext("value + 1", context));
console.log(runInNewContext("value * 2", { value: 21 }));
