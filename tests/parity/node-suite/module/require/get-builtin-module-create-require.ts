// A literal require through a createRequire that comes from
// process.getBuiltinModule loads the package that its resolve() finds.
const getBuiltinModule = (globalThis as any).process?.getBuiltinModule;
const requireFrom = getBuiltinModule("module").createRequire(import.meta.url);
console.log(requireFrom.resolve("parity-conditions").endsWith("require.cjs"));
console.log(requireFrom("parity-conditions"));

const { createRequire: make } = process.getBuiltinModule("module"); // destructured
const req = make(import.meta.url);
console.log(req("parity-conditions") === requireFrom("parity-conditions"));

// The same method name on another object is the program's own loader.
const other = {
  getBuiltinModule: (_id: string) => ({
    createRequire: (_url: string) => (id: string) => `custom ${id}`,
  }),
};
const custom = other.getBuiltinModule("module").createRequire(import.meta.url);
console.log(custom("parity-conditions"));
