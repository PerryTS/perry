// Test: an import() with a computed specifier that names a builtin at run
// time resolves to the builtin namespace, next to a literal import() of a
// compiled module in the same program; an unknown computed specifier
// rejects with ERR_MODULE_NOT_FOUND.

async function load(spec: string): Promise<any> {
  return import(spec);
}

async function main(): Promise<void> {
  const local = await import("./fixtures/dynamic_import_compiled_target.ts");
  console.log(local.label);
  const os = await load(["node", "os"].join(":"));
  console.log(typeof os.platform, typeof os.EOL);
  const path = await load("node:" + "path");
  console.log(path.join("a", "b"));
  try {
    await load("./missing_" + "module.js");
    console.log("resolved");
  } catch (e: any) {
    console.log(e.code);
  }
}

main();
