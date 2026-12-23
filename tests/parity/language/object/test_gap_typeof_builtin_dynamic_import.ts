// A module reached only through `import()` replaces builtins. `typeof` reads the live value, before and after.
const show = (when: string) => console.log(when, typeof Math.min, typeof Math.max, typeof JSON.parse, typeof setTimeout, typeof setTimeout === "function");
show("before");
const m = await import("./fixtures/builtin_member_store_on_load.ts");
show("after");
console.log(m.loaded, Math.min, setTimeout);
