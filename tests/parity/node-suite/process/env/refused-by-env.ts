// `process.env` cannot be made less than extensible, and a Symbol is neither a
// name nor a value of it.
const show = (name: string, run: () => any) => {
  try {
    const value = run();
    console.log(name, value === process.env ? "env" : value);
  } catch (e: any) {
    console.log(name, e.name, e.message);
  }
};
const env: any = process.env;
const key = Symbol("s");
show("freeze", () => Object.freeze(env));
show("seal", () => Object.seal(env));
show("preventExtensions", () => Object.preventExtensions(env));
show("Reflect.preventExtensions", () => Reflect.preventExtensions(env));
show("integrity", () => [Object.isFrozen(env), Object.isSealed(env), Object.isExtensible(env)].join());
show("in", () => key in env);
show("get", () => env[key]);
show("set", () => (env[key] = "1"));
show("Reflect.set", () => Reflect.set(env, key, "1"));
show("define", () => Object.defineProperty(env, key, { value: "1", configurable: true, enumerable: true, writable: true }));
show("define, not writable", () => Object.defineProperty(env, key, { value: "1" }));
show("define, accessor", () => Object.defineProperty(env, key, { get: () => "1" }));
show("assign", () => Object.assign(env, { [key]: "1" }));
show("delete", () => delete env[key]);
show("own", () => Object.hasOwn(env, key) || Object.getOwnPropertySymbols(env).length);
show("value", () => (env.REFUSED_A = key));
show("value, computed name", () => (env[["REFUSED", "B"].join("_")] = key));
show("value, Reflect.set", () => Reflect.set(env, "REFUSED_C", key));
show("value, assign", () => Object.assign(env, { REFUSED_D: key }));
show("nothing stored", () => Object.keys(env).filter((name) => name.startsWith("REFUSED_")).length);
show("still writable", () => ((env.ACCEPTED = 1), env.ACCEPTED));
