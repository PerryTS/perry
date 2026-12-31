// On Windows a backslash separates the parts of a relative path of `require`;
// elsewhere it is a character of the name.
for (const load of [
  () => require(".\\fixtures\\require_extensions\\only_cjs\\index.cjs"),
  () => require("./fixtures\\require_extensions\\only_cjs\\index.cjs"),
  () => require("..\\module\\fixtures\\require_extensions\\js"),
  () => require("./fixtures/require_extensions/only_cjs/index.cjs"),
]) {
  try { console.log(load()); } catch (e) { console.log(e.code); }
}
const name = [".", "fixtures", "require_extensions", "js", "index.js"].join("\\");
try { console.log(require(name)); } catch (e) { console.log(e.code); }
