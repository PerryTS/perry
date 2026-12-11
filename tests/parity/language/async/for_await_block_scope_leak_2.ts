// Regression test: a `for await` over an *untyped* async iterable leaked the lowering context's
// `inside_block_scope` counter.
async function main() {
  async function* gen() { yield 1; yield 2; yield 3; }
  let sum = 0;
  for await (const x of (gen() as any)) { sum += x; }
  console.log("sum", sum);
}
main();
