// releaseLock() rejects the reads that wait, and the next chunk goes to the
// reader that comes after (#17896).
const say = (n: string) => [(v: any) => console.log(n, "resolved", JSON.stringify(v)), (e: any) => console.log(n, "rejected", e?.name, e?.code, e?.message)] as const;
const wait = () => new Promise((r) => setTimeout(r, 5));
for (const type of [undefined, "bytes"] as any[]) {
  let c: any;
  const s: any = new ReadableStream({ type, start(x: any) { c = x; } } as any);
  const r = s.getReader();
  const n = type ?? "default";
  r.closed.then(...say(n + " closed"));
  r.read().then(...say(n + " read 1"));
  r.read().then(...say(n + " read 2"));
  await wait();
  r.releaseLock();
  await wait();
  r.closed.then(...say(n + " closed after"));
  r.read().then(...say(n + " released read"));
  r.cancel().then(...say(n + " released cancel"));
  await wait();
  const r2 = s.getReader();
  r2.read().then(...say(n + " second reader"));
  c.enqueue(new Uint8Array([1, 2]));
  await wait();
  c.close();
  await r2.closed;
  r2.releaseLock();
  r2.closed.then(...say(n + " closed stream"));
  await wait();
}
{
  // A BYOB read that waits rejects too; bytes the source had in hand stay.
  for (const answer of ["enqueue", "respond", "respondWithNewView"]) {
    let c: any;
    const s: any = new ReadableStream({ type: "bytes", start(x: any) { c = x; } } as any);
    const r = s.getReader({ mode: "byob" });
    r.closed.then(...say(answer + " byob closed"));
    r.read(new Uint8Array(4)).then(...say(answer + " byob read 1"));
    r.read(new Uint8Array(4)).then(...say(answer + " byob read 2"));
    await wait();
    const request = c.byobRequest;
    r.releaseLock();
    await wait();
    const r2 = s.getReader();
    r2.read().then(...say(answer + " second reader"));
    if (answer === "enqueue") c.enqueue(new Uint8Array([1, 2]));
    else {
      request.view[0] = 8;
      request.view[1] = 9;
      if (answer === "respond") request.respond(2);
      else request.respondWithNewView(new Uint8Array(request.view.buffer, 0, 2));
    }
    await wait();
    console.log("request after", c.byobRequest);
  }
}
{
  // Released, then closed: a default reader and a BYOB reader both end.
  let c: any;
  const s: any = new ReadableStream({ type: "bytes", start(x: any) { c = x; } } as any);
  const r = s.getReader({ mode: "byob" });
  r.read(new Uint8Array(4)).catch(() => {});
  await wait();
  r.releaseLock();
  const r2 = s.getReader({ mode: "byob" });
  r2.read(new Uint8Array(3)).then(...say("next byob"));
  c.enqueue(new Uint8Array([1, 2, 3, 4, 5]));
  await wait();
  r2.read(new Uint8Array(3)).then(...say("rest"));
  await wait();
}
{
  // The reader a pipe held takes nothing after the pipe ends.
  let c: any;
  const s = new ReadableStream({ start(x) { c = x; } });
  const stop = new AbortController();
  const pipe = s.pipeTo(new WritableStream(), { signal: stop.signal, preventCancel: true });
  await wait();
  stop.abort(new Error("stop"));
  await pipe.catch((e) => console.log("pipe", e.message));
  s.getReader().read().then(...say("after pipe"));
  c.enqueue("kept");
  await wait();
}
