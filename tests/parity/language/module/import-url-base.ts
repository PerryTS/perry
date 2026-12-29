// `import(new URL("<relative path>", <base>))` loads the file beside this
// module when the base computed at run time puts the address there, and no
// other address does.
import { pathToFileURL } from "node:url";

const base = pathToFileURL(process.argv[1]).href;

async function report(label: string, load: () => Promise<any>): Promise<any> {
  try {
    const module = await load();
    console.log(label, Object.keys(module).join());
    return module;
  } catch (error: any) {
    console.log(label, error.name, error.code);
  }
}

async function main(): Promise<void> {
  console.log("start");
  const first = await report("argv", () =>
    import(new URL("./fixtures/import_url_base/counted.ts", pathToFileURL(process.argv[1])).href));
  const again = await report("variable", () =>
    import(new URL("fixtures/import_url_base/counted.ts", base).href));
  console.log("one module", first === again, first.next(), again.next(), first.count);

  const literal = await import("./fixtures/import_url_base/counted.ts");
  console.log("literal is the same", literal === first, literal.count);

  await report("URL object", () =>
    import(new URL("./fixtures/import_url_base/counted.ts", import.meta.url) as any));
  await report("String()", () =>
    import(String(new URL("./fixtures/import_url_base/counted.ts", base))));
  const spaced = await report("encoded", () =>
    import(new URL("./fixtures/import_url_base/with%20space.mjs", base).href));
  console.log(spaced.name);

  for (const wrong of [new URL("/nowhere/at/all.ts", base).href, new URL("./fixtures/", base).href]) {
    await report("wrong base", () =>
      import(new URL("./fixtures/import_url_base/unreached.ts", wrong).href));
  }
  await report("missing", () =>
    import(new URL("./fixtures/import_url_base/missing.ts", base).href));
  await report("does not parse", () =>
    import(new URL("./fixtures/import_url_base/broken.js", base).href));
  // A dependency that is not installed fails that import, and none of its modules run.
  await report("package", () =>
    import(new URL("./fixtures/import_url_base/needs_package.mjs", base).href));
  await report("re-exported package", () =>
    import(new URL("./fixtures/import_url_base/reexports_package.mjs", base).href));
  await report("package below", () =>
    import(new URL("./fixtures/import_url_base/needs_package_below.mjs", base).href));
  await report("no base", () =>
    import(new URL("./fixtures/import_url_base/counted.ts", undefined as any).href));
}

main();
