// `require` of a path without its extension tries `.js`, `.json` and `.node`.
const tries = [
  () => require("./fixtures/require_extensions/js"),
  () => require("./fixtures/require_extensions/js/index"),
  () => require("./fixtures/require_extensions/only_cjs"),
  () => require("./fixtures/require_extensions/only_cjs/index"),
  () => require("./fixtures/require_extensions/only_mjs"),
  () => require("./fixtures/require_extensions/only_cjs/index.cjs"),
];
for (const load of tries) {
  try { console.log(load()); } catch (e) { console.log(e.code); }
}
