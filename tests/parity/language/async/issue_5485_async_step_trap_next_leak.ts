// Regression test for #5485: an async function must resolve with its own `return` value, not the
// value of an intermediate `await`.
const tick = (): Promise<void> => new Promise((r) => setTimeout(() => r(), 0));
async function inner(): Promise<{ allowed: boolean }> {
  await tick();
  return { allowed: true };
}
// The #5485 leak case: a catch-handler `await` of a nested async fn. The
// enclosing async fn must resolve with its OWN return value ("wrap:{...}"),
// not the inner await's intermediate value ({allowed:true}). On the buggy
// runtime the nested call's `js_async_step_done` settled this fn's result
// promise prematurely with {allowed:true}.
async function tryCatchAwait(): Promise<string> {
  try {
    await Promise.reject(new Error("e"));
  } catch {
    const r = await inner();
    return "wrap:" + JSON.stringify(r);
  }
  return "x";
}
async function main(): Promise<void> {
  console.log("B=" + (await tryCatchAwait()));
}
void main();
