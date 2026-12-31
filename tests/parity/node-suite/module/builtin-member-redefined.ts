// Members a program adds to a builtin module's object: delete with a key that
// is no string, and assignment, reads and enumeration after defineProperty.
import os from "node:os";
import path from "node:path";

const attempt = (run: () => void) => {
  try {
    run();
    return "ok";
  } catch (error: any) {
    return error.constructor.name;
  }
};

function show(name: string, target: any, afterDelete: boolean) {
  console.log(name);
  const keys: any[] = [7, 1.5, -1, 1e21, true, null, undefined, 9n, { toString: () => "object" }];
  for (const key of keys) {
    target[key] = "stored";
    console.log(String(key), target[key], delete target[key], target[key], key in target);
  }
  if (afterDelete) {
    target.gone = 1;
    delete target.gone;
  }

  target.hidden = 2;
  Object.defineProperty(target, "hidden", { enumerable: false });
  console.log(target.hidden);
  target.hidden = 5;
  console.log(target.hidden, Reflect.get(target, "hidden"), Object.getOwnPropertyDescriptor(target, "hidden"));
  console.log(Object.keys(target).includes("hidden"));

  target.valued = 1;
  Object.defineProperty(target, "valued", { value: 2 });
  console.log(target.valued, Object.keys(target).includes("valued"));

  Object.defineProperty(target, "defined", { value: 9, enumerable: true, writable: true });
  console.log(target.defined, Object.keys(target).includes("defined"));
  const key = "defined";
  target[key] = 10;
  console.log(target.defined, target[key], { ...target }.defined);

  Object.defineProperty(target, "fixed", { value: 1 });
  console.log(attempt(() => { target.fixed = 2; }), attempt(() => { Object.assign(target, { fixed: 3 }); }));
  console.log(target.fixed, Reflect.set(target, "fixed", 4), target.fixed, Reflect.deleteProperty(target, "fixed"));

  let seen: any;
  Object.defineProperty(target, "accessor", { get: () => "got " + seen, set(value) { seen = value; }, configurable: true });
  target.accessor = 3;
  console.log(target.accessor, Reflect.set(target, "accessor", 4), target.accessor);
  Object.defineProperty(target, "accessor", { set: undefined });
  console.log(attempt(() => { target.accessor = 5; }), target.accessor);
  Object.defineProperty(target, "accessor", { value: 6, writable: true });
  target.accessor = 7;
  console.log(target.accessor, delete target.accessor, target.accessor, "accessor" in target);
}

// The first use of the console object: the definition fills in the global.
const target: any = console;
Object.defineProperty(target, "added", { value: { a: 1 }, writable: true, configurable: true });
target.added = { a: 2 };
const added = target.added;
console.log(added, target["added"] === added, Reflect.get(target, "added") === added, delete target.added, target.added);

show("path", path, false);
show("os", os, true);
show("ordinary object", {}, true);
