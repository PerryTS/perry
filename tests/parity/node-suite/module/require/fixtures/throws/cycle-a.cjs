exports.a1 = 1;
globalThis.__aRuns = (globalThis.__aRuns || 0) + 1;
function b() {
  try {
    return require("./cycle-b.cjs").name;
  } catch (e) {
    return "failed: " + e.message;
  }
}
exports.first = b();
exports.second = b();
