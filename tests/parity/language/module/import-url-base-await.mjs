// The base comes from an async function and the module it names awaits at its
// top level: both importers wait for its one evaluation.
async function resolveBase() {
  if (globalThis.location?.href) return globalThis.location.href;
  const { pathToFileURL } = await import("node:url");
  return pathToFileURL(globalThis.process.argv[1]).href;
}

console.log("start");
const BASE = await resolveBase();
const { value } = await import(new URL("./fixtures/import_url_base/awaits.mjs", BASE).href);
console.log(value);
const [a, b] = await Promise.all([
  import(new URL("./fixtures/import_url_base/awaits.mjs", BASE).href),
  import(new URL("./fixtures/import_url_base/awaits.mjs", BASE)),
]);
console.log(a === b, a.value);
