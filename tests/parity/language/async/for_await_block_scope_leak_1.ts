// Regression test: a `for await` over an *untyped* async iterable leaked the lowering context's
// `inside_block_scope` counter.
var L = (q: any, K?: any) => () => (q && (K = q((q = 0) as any)), K);
async function leak() {
  for await (const x of (async function* () {})()) { void x; }
}
var e8 = L(() => "K8type:" + typeof K8);
var K8 = L(() => "ok");
console.log(e8());
