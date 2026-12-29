// The functions of node:timers have their names, and refuse a callback that is
// no function, whichever way the program reaches them.
import Timers, { setTimeout as later, setInterval as every, setImmediate as soon } from "node:timers";
import * as Space from "node:timers";

const names = ["setTimeout", "setInterval", "setImmediate", "clearTimeout", "clearInterval", "clearImmediate"] as const;
for (const name of names) console.log((Timers as any)[name].name, (Space as any)[name].name);
console.log(later.name, every.name, soon.name);

const forms: Record<string, any> = {
  "default setTimeout": Timers.setTimeout,
  "namespace setInterval": Space.setInterval,
  "default setImmediate": Timers.setImmediate,
  "renamed setTimeout": later,
  "renamed setInterval": every,
  "renamed setImmediate": soon,
};
for (const [form, schedule] of Object.entries(forms)) {
  for (const bad of ["text", undefined, null, 5, {}]) {
    try {
      schedule(bad, 1);
      console.log(form, "accepted", bad);
    } catch (error: any) {
      console.log(form, error.name, error.code);
    }
  }
}
try {
  later("text" as any, 1);
} catch (error: any) {
  console.log(error.message);
}
later((value: string) => console.log("ran", value), 1, "a");

// A Proxy of a function is a function.
const ran = (label: string) => new Promise<void>((resolve) => {
  const proxy: any = new Proxy(() => {}, { apply: (_target, _self, args) => { console.log("proxy", label, ...args); resolve(); } });
  if (label === "setImmediate") Space.setImmediate(proxy, 1);
  else if (label === "renamed") later(proxy, 1, 2);
  else Space.setTimeout(proxy, 1, 3);
});
for (const label of ["setTimeout", "setImmediate", "renamed"]) await ran(label);
try {
  later(new Proxy({}, {}) as any, 1);
} catch (error: any) {
  console.log("proxy of an object", error.code);
}
