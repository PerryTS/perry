// Test: an import() whose specifier is a string literal naming a compiled
// module, in a program that registers no loader hooks. The site resolves to
// the compiled namespace (awaited twice: the same namespace object), and its
// no-match arm links no builtin-module fallback.

async function main(): Promise<void> {
  const first = await import("./fixtures/dynamic_import_compiled_target.ts");
  console.log(first.label);
  console.log(new first.Panel(4).render());
  const again = await import("./fixtures/dynamic_import_compiled_target.ts");
  console.log(again === first);
  console.log(Object.keys(first).sort().join(","));
}

main().then(() => console.log("done"));
