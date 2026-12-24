// Regression test for #5437 (Next.js ResponseCache `handleGet` wall): a function-nested class that
// captures an enclosing local which is assigned LATER in the same function body (after the class's
// hoisted declaration) read `undefined` for that capture inside its methods.
// Control: class declared AFTER the captured local is assigned. The snapshot is correct here; must
// keep working (and did on the pre-fix compiler).
"use strict";
async function getIC(n) { return { get: (k) => ({ hit: k, n }) }; }
class RC {
  async handleResponse(n) {
    const incrementalCache = (this.ic) || (await getIC(n));
    class f {
      handleGet(e) { return incrementalCache.get(e); }
    }
    const r = new f();
    return r.handleGet(n);
  }
}
(async () => {
  const rc = new RC();
  console.log(JSON.stringify(await rc.handleResponse(7)));
})();
