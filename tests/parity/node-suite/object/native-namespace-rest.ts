// Object rest copies the members of a builtin namespace, as spread does.
import * as os from "node:os";
import fs from "node:fs";
import path from "node:path";
import * as pathNamespace from "node:path";

const { errno, ...tables }: any = os.constants;
console.log(typeof errno, Object.keys(tables).sort().join(), "errno" in tables, "__module__" in tables);
console.log(tables.signals ? tables.signals.SIGINT : "none");

const { F_OK, O_RDONLY, ...flags }: any = fs.constants;
console.log(F_OK, O_RDONLY, "F_OK" in flags, "O_RDONLY" in flags, "__module__" in flags);
console.log(flags.R_OK ? flags.R_OK : "none", Object.keys(flags).length === Object.keys(fs.constants).length - 2);

const signal = ({ SIGINT, ...others }: any) => [SIGINT, others.SIGTERM, others.SIGINT];
console.log(signal(os.constants.signals));

let low: any, levels: any;
({ PRIORITY_LOW: low, ...levels } = os.constants.priority as any);
console.log(low, Object.keys(levels));

const name = "err" + "no";
const { [name]: table, ...named }: any = os.constants;
console.log(table === errno, "errno" in named, "signals" in named);

const { join, ...rest }: any = path;
console.log(join("a", "b"), rest.join, rest.basename("/x/y"));
const { sep, ...members }: any = pathNamespace;
console.log(sep, "sep" in members, members.basename("/x/y"));

// The rest object is a plain copy; an excluded accessor does not run.
let runs = 0;
const priority: any = os.constants.priority;
priority.added = 1;
Object.defineProperty(priority, "added", { get: () => ++runs, enumerable: true, configurable: true });
const { added, ...plain } = priority;
console.log(added, runs, "added" in plain, Object.getPrototypeOf(plain) === Object.prototype);
plain.PRIORITY_LOW = 0;
console.log(priority.PRIORITY_LOW);
delete priority.added;

// The rest object defines its keys: an inherited setter does not run.
priority.constructor = "own";
const builtin = Object.getOwnPropertyDescriptor(Object.prototype, "constructor")!;
Object.defineProperty(Object.prototype, "constructor", { set() { console.log("setter"); }, configurable: true });
const { PRIORITY_LOW, ...defined } = priority;
Object.defineProperty(Object.prototype, "constructor", builtin);
console.log(Object.hasOwn(defined, "constructor"), defined.constructor);
delete priority.constructor;
