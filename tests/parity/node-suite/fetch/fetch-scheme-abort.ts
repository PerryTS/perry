// The bytes are available at dispatch, but fetch is still pending.
async function outcome(p: Promise<Response>, signal: AbortSignal) {
  try {
    const response = await p;
    return "ok " + (await response.text());
  } catch (error: any) {
    return error.name + " " + (error === signal.reason);
  }
}

async function check(url: string) {
  const before = AbortSignal.abort();
  console.log("before", await outcome(fetch(url, { signal: before }), before));

  const controller = new AbortController();
  const pending = fetch(url, { signal: controller.signal });
  controller.abort();
  console.log("during", await outcome(pending, controller.signal));

  const queued = new AbortController();
  const next = fetch(url, { signal: queued.signal });
  queueMicrotask(() => queued.abort());
  console.log("microtask", await outcome(next, queued.signal));

  const custom = new AbortController();
  const request = new Request(url, { signal: custom.signal });
  const fromRequest = fetch(request);
  custom.abort({ name: "custom" });
  console.log("request", await outcome(fromRequest, custom.signal));

  const late = new AbortController();
  const settled = fetch(url, { signal: late.signal });
  const response = await settled;
  await response.text();
  late.abort();
  console.log("after", (await settled) === response);

  const timeout = AbortSignal.timeout(60000);
  console.log("timer", await outcome(fetch(url, { signal: timeout }), timeout));
  const expired = AbortSignal.timeout(0);
  await new Promise<void>((resolve) => setTimeout(resolve, 20));
  console.log("expired", await outcome(fetch(url, { signal: expired }), expired));
}

const blob = URL.createObjectURL(new Blob(["blob"]));
await check(blob);
URL.revokeObjectURL(blob);
await check("data:,data");

// A shared signal cancels all its pending results, including local failures.
const shared = new AbortController();
const other = new AbortController();
const first = fetch("data:,one", { signal: shared.signal });
const independent = fetch("data:,two", { signal: other.signal });
const invalid = fetch("data:bad", { signal: shared.signal });
shared.abort({ name: "shared" });
console.log("first", await outcome(first, shared.signal));
console.log("other", await outcome(independent, other.signal));
console.log("invalid", await outcome(invalid, shared.signal));
