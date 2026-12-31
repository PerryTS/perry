// Each call of an async function starts from its first state: a later call must
// not see the finished state of the one before.

async function f(): Promise<string> {
  await Promise.resolve();
  return "hello";
}

(async () => {
  const r1 = await f();
  const r2 = await f();
  const r3 = await f();
  console.log(r1 + "," + r2 + "," + r3);
})();
