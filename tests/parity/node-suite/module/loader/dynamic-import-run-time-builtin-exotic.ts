// The namespace of a builtin with a run-time name is a module namespace exotic
// object: tagged, sealed, and no store or delete reaches its exports.
export {};
const load = (id: string): Promise<any> => import(["node", id].join(":"));
const namespace = await load("os");

const tag = Object.getOwnPropertyDescriptor(namespace, Symbol.toStringTag);
console.log(namespace[Symbol.toStringTag], JSON.stringify(tag));
console.log(Object.getOwnPropertySymbols(namespace).length, typeof Reflect.ownKeys(namespace).at(-1));
console.log(Object.isSealed(namespace), Object.isFrozen(namespace), Object.isExtensible(namespace));

const refused = (label: string, change: () => unknown) => {
  try {
    change();
    console.log(label, "accepted");
  } catch (error: any) {
    console.log(label, error.name);
  }
};
for (const name of ["EOL", "default", "added"]) {
  refused(`store ${name}`, () => (namespace[name] = 1));
  console.log(Reflect.set(namespace, name, 1), Reflect.deleteProperty(namespace, name));
}
refused("delete default", () => delete namespace.default);
for (const name of ["EOL", "default"]) {
  const { writable, enumerable, configurable } = Object.getOwnPropertyDescriptor(namespace, name)!;
  console.log(name, writable, enumerable, configurable);
}
console.log(namespace.EOL === "\n", namespace.default === process.getBuiltinModule("os"), "added" in namespace);
