// A timer callback that schedules another timer from a microtask must not run
// that timer while the first callback is still on the stack.
let depth = 0;

async function step(): Promise<void> {
  depth++;
  console.log("timer:" + depth);
  if (depth < 180) {
    setTimeout(step, 0);
    await Promise.resolve(depth);
  }
}

setTimeout(step, 0);
process.on("exit", () => console.log("done:" + depth));
