// parity-node-argv: --expose-gc
// A finished async function keeps nothing of what it awaited.
declare function gc(): void;

class Box {
  x = 1;
}

let refs: WeakRef<object>[] = [];
const pause = () => new Promise<void>((resolve) => setTimeout(resolve, 1));

async function make(): Promise<object> {
  const box = new Box();
  refs.push(new WeakRef(box));
  return box;
}

async function awaitOnly(): Promise<void> {
  await make();
}

async function awaitTwice(): Promise<void> {
  await make();
  await 0;
}

async function awaitAndReturn(): Promise<number> {
  await make();
  return 1;
}

async function repeat(count: number, run: () => Promise<unknown>): Promise<void> {
  for (let i = 0; i < count; i++) await run();
}

for (const run of [awaitOnly, awaitTwice, awaitAndReturn]) {
  refs = [];
  await repeat(10, run);
  for (let i = 0; i < 3; i++) {
    await pause();
    gc();
  }
  await pause();
  // The stack may still name the last one.
  const alive = refs.filter((ref) => ref.deref() !== undefined).length;
  console.log(run.name, refs.length, alive <= 1);
}
