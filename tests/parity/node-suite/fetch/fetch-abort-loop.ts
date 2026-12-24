import { createHook } from "node:async_hooks";

// Many local results settle in one turn, half of them replaced by an abort.
const COUNT = 256;
const wrong: string[] = [];
let ok = 0;
let refused = 0;
let aborted = 0;
for (let round = 0; round < 8; round++) {
  const jobs: { i: number; reason: { id: number; text: string }; result: Promise<Response> }[] = [];
  const controllers: AbortController[] = [];
  for (let i = 0; i < COUNT; i++) {
    const controller = new AbortController();
    const url = i % 4 < 2 ? "data:,body" + i : "none" + (i % 3) + ":x";
    controllers.push(controller);
    jobs.push({
      i,
      reason: { id: round * COUNT + i, text: "reason " + i },
      result: fetch(url, { signal: controller.signal }),
    });
  }
  for (const job of jobs) if (job.i % 2 === 1) controllers[job.i].abort(job.reason);
  const settled = await Promise.allSettled(jobs.map((job) => job.result));
  for (const { i, reason } of jobs) {
    const result = settled[i];
    if (i % 2 === 1) {
      aborted++;
      const actual = result.status === "rejected" ? result.reason : undefined;
      if (actual !== reason || actual.id !== round * COUNT + i || actual.text !== "reason " + i) {
        wrong.push("abort " + round + " " + i);
      }
    } else if (i % 4 < 2) {
      ok++;
      const text = result.status === "fulfilled" ? await result.value.text() : result.status;
      if (text !== "body" + i) wrong.push("data " + round + " " + i + " " + text);
    } else {
      refused++;
      const error: any = result.status === "rejected" ? result.reason : undefined;
      const text = error?.name + ": " + error?.message + ": " + error?.cause?.message;
      if (text !== "TypeError: fetch failed: unknown scheme") {
        wrong.push("scheme " + round + " " + i + " " + text);
      }
    }
  }
}
console.log("loop", ok, refused, aborted, "wrong", wrong.length, wrong.slice(0, 5).join("; "));

// The first settled fetch aborts the ones that wait behind it.
async function abortFromHook(label: string, urls: string[]) {
  const controllers = urls.map(() => new AbortController());
  const reasons = urls.map((_, i) => ({ name: "reason" + i }));
  const first = new Set<number>();
  let creating = false;
  let armed = false;
  const hook = createHook({
    init(id, type) {
      if (creating && type === "PROMISE") first.add(id);
    },
    promiseResolve(id) {
      if (!armed || !first.has(id)) return;
      armed = false;
      for (let i = 1; i < controllers.length; i++) controllers[i].abort(reasons[i]);
    },
  });
  hook.enable();
  const pending = urls.map((url, i) => {
    creating = i === 0;
    const result = fetch(url, { signal: controllers[i].signal });
    creating = false;
    return result;
  });
  armed = true;
  const settled = await Promise.allSettled(pending);
  hook.disable();
  settled.forEach((result, i) => {
    if (result.status === "fulfilled") console.log(label, i, "ok", result.value.status);
    else console.log(label, i, "rejected", result.reason === reasons[i], result.reason.name);
  });
}
await abortFromHook("data", ["data:,a", "data:,b", "data:,c"]);
await abortFromHook("refused", ["none:a", "none:b", "data:,c"]);
