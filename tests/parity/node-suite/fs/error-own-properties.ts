// The own properties of an fs error: which, in which order, with which
// attributes, and what reflection, JSON and later writes make of them.
import * as fs from "node:fs";
import { inspect } from "node:util";

const missing = "/nonexistent-perry-dir/a";
const target = "/nonexistent-perry-dir/b";

function caught(run: () => void): any {
  try {
    run();
  } catch (error) {
    return error;
  }
  throw new Error("did not throw");
}

function show(label: string, error: any) {
  console.log("== " + label);
  console.log(Object.keys(error).join());
  console.log(JSON.stringify(error));
  console.log(inspect({ ...error }));
  const seen: string[] = [];
  for (const key in error) seen.push(key);
  console.log(seen.join());
  for (const key of Object.keys(error)) {
    console.log(key, JSON.stringify(Object.getOwnPropertyDescriptor(error, key)), typeof error[key]);
  }
  console.log(error instanceof Error, error.name, error.message);
  console.log(error.stack.split("\n")[0]);
  console.log(Object.hasOwn(error, "path"), Object.hasOwn(error, "dest"), "dest" in error);
}

show("path", caught(() => fs.readFileSync(missing)));
console.log(/\n\s+at /.test(caught(() => fs.readFileSync(missing)).stack));
show("path and dest", caught(() => fs.renameSync(missing, target)));
show("no path", caught(() => fs.closeSync(987654)));
show("stat", caught(() => fs.statSync(missing)));

// Writes after birth: a new key goes last, a rewritten one keeps its place, a
// deleted one comes back at the end. No error sees the keys of another.
const first = caught(() => fs.readFileSync(missing));
const second = caught(() => fs.readFileSync(missing));
first.extra = 1;
first.code = "CHANGED";
delete first.syscall;
first.syscall = "again";
first.more = { nested: true };
first.last = "x";
console.log(JSON.stringify(first));
console.log(JSON.stringify(second));
Object.defineProperty(second, "errno", { enumerable: false });
console.log(Object.keys(second).join(), second.errno === first.errno);
Object.freeze(second);
console.log(Object.isFrozen(second), Reflect.set(second, "code", "no"), second.code);

// Many live errors across collections keep their own strings.
const kept: any[] = [];
for (let i = 0; i < 4000; i++) {
  kept.push(caught(() => fs.readFileSync(missing + i)));
}
let wrong = 0;
for (let i = 0; i < kept.length; i++) {
  const error = kept[i];
  if (error.path !== missing + i || error.code !== "ENOENT" || error.syscall !== "open" || error.errno !== kept[0].errno) wrong++;
  if (Object.keys(error).join() !== "errno,code,syscall,path") wrong++;
}
console.log("wrong", wrong);

fs.readFile(missing, (callbackError: any) => {
  show("callback", callbackError);
  fs.promises.rename(missing, target).catch((error: any) => {
    console.log(Object.keys(error).join(), JSON.stringify(error));
  });
});
