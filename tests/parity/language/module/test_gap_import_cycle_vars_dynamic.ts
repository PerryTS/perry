// A cycle reached only through dynamic import, twice at the same time.
const load = () => import("./fixtures/import_cycle/vars_registry.ts");
const [first, second] = await Promise.all([load(), load()]);
console.log(first === second, first.list(), first.register("three"), JSON.stringify(second.registry));
