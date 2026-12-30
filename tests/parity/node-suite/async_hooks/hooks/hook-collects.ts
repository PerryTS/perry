// A hook allocates much more than the young space holds. The timer, the
// native completion and the promise machinery around it keep their values.
import { AsyncResource, createHook, executionAsyncId } from "node:async_hooks";
import * as fs from "node:fs";

function work(): number {
  let rows = 0;
  for (let i = 0; i < 25; i++) {
    const batch: object[] = [];
    for (let j = 0; j < 20000; j++) batch.push({ j });
    rows += batch.length;
  }
  return rows;
}

const calls = { init: 0, before: 0, after: 0, destroy: 0, promiseResolve: 0 };
const kinds = ["init", "before", "after", "destroy", "promiseResolve"] as const;

async function settle(n: number): Promise<{ n: number }> {
  const value = await Promise.resolve({ n });
  return { n: value.n + 1 };
}

for (const kind of kinds) {
  const hook = createHook({
    [kind]() {
      if (calls[kind]++ < 12) work();
    },
  }).enable();

  await new Promise<void>((resolve) => {
    setTimeout(
      (first: { v: number }, second: string) => {
        console.log(kind, "timeout", first.v, second);
        resolve();
      },
      1,
      { v: 5 },
      "x".repeat(3) + kind,
    );
  });
  await new Promise<void>((resolve) => {
    setImmediate((arg: { v: number }) => {
      console.log(kind, "immediate", arg.v);
      resolve();
    }, { v: 6 });
  });
  await new Promise<void>((resolve) => {
    process.nextTick((arg: { v: number }) => {
      console.log(kind, "tick", arg.v);
      resolve();
    }, { v: 7 });
  });
  await new Promise<void>((resolve) => {
    fs.stat(".", (error, stats) => {
      console.log(kind, "stat", error, stats.isDirectory());
      resolve();
    });
  });
  const all = await Promise.all([settle(1), settle(2)].map((p) => p.then((x) => ({ y: x.n }))));
  console.log(kind, "all", all);
  const resource = new AsyncResource("HookCollects");
  console.log(
    kind,
    "scope",
    resource.runInAsyncScope((a: { v: number }) => a.v + (executionAsyncId() === resource.asyncId() ? 1 : 0), null, {
      v: 8,
    }),
  );
  resource.emitDestroy();
  await new Promise<void>((resolve) => setImmediate(resolve));
  hook.disable();
  console.log(kind, calls[kind] > 0);
}

// The options object and an inferred resource name are read through accessors.
const options = {
  get triggerAsyncId() {
    work();
    return 1;
  },
  get requireManualDestroy() {
    work();
    return true;
  },
};
console.log("trigger", new AsyncResource("Accessor", options).triggerAsyncId());
function named(this: { tag: string }, value: number) {
  return this.tag + value;
}
Object.defineProperty(named, "name", {
  get() {
    work();
    return "accessor";
  },
});
console.log(AsyncResource.bind(named, undefined, { tag: "bound" + 1 })(2));
