// An fs error through the operations that copy or look up own properties:
// a key the error lacks is looked up on the error's prototype chain.
import * as fs from "node:fs";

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
  console.log(JSON.stringify(error));
  console.log(JSON.stringify({ error, list: [{ error }] }));
  console.log(Object.keys(error).join(), Object.values(error).join(), Object.entries(error).length);
  console.log(Object.getOwnPropertyNames(error).includes("code"), Reflect.ownKeys(error).includes("path"));
  const spread: any = { ...error };
  console.log(JSON.stringify(spread), Object.getPrototypeOf(spread) === Object.prototype);
  console.log(spread instanceof Error, spread.message, spread.stack, "name" in spread);
  console.log(JSON.stringify(Object.assign({ first: 0 }, error)));
  const { code, ...rest } = error;
  console.log(code, JSON.stringify(rest));
  const clone: any = structuredClone(error);
  console.log(clone instanceof Error, clone.name, clone.message === error.message, Object.keys(clone).join());
  console.log(clone.code, clone.path);

  console.log(error.nope, "nope" in error, Object.hasOwn(error, "nope"));
  const key = ["no", "pe"].join("");
  console.log(error[key], key in error, Reflect.get(error, key), Reflect.has(error, key));
  console.log(error.name, Object.hasOwn(error, "name"), typeof error.toString, typeof error.hasOwnProperty);
  console.log(error.toString === Error.prototype.toString, error.constructor === Error);
  console.log(String(error) === "Error: " + error.message);
}

show("path", caught(() => fs.readFileSync(missing)));
show("path and dest", caught(() => fs.renameSync(missing, target)));

// A key added to Error.prototype is inherited, before and after a first miss.
const error = caught(() => fs.readFileSync(missing));
console.log(error.nope, error.path);
(Error.prototype as any).nope = "inherited";
(Error.prototype as any).dest = "proto dest";
console.log(error.nope, "nope" in error, Object.hasOwn(error, "nope"), error.dest);
const later = caught(() => fs.readFileSync(missing));
const key = ["no", "pe"].join("");
console.log(later.nope, later[key], Reflect.get(later, key), later.dest, Object.keys(later).join());
console.log(JSON.stringify(later), JSON.stringify({ ...later }));
console.log(caught(() => fs.renameSync(missing, target)).dest);
delete (Error.prototype as any).nope;
delete (Error.prototype as any).dest;
console.log(error.nope, later.dest, "nope" in later);
