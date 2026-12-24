// A byte stream with an `autoAllocateChunkSize` gives its source a buffer, in
// `controller.byobRequest`, for every read that brings none.
const source = (size: any, pull: (c: any) => any, more: any = {}): ReadableStream =>
  new ReadableStream({ type: "bytes", autoAllocateChunkSize: size, pull, ...more } as any);
const show = (name: string, r: any) =>
  console.log(name, r.done, r.value && r.value.constructor.name, r.value && Array.from(r.value).join());

async function main() {
  // The options as a literal in the call.
  const literal = new ReadableStream({
    type: "bytes",
    autoAllocateChunkSize: 16,
    pull(c: any) {
      const view = c.byobRequest?.view;
      console.log("view", view?.constructor.name, view?.byteOffset, view?.byteLength);
      if (!view) return c.close();
      view[0] = 7;
      c.byobRequest.respond(1);
      console.log("answered", view.byteLength, c.byobRequest);
      c.close();
    },
  } as any);
  const reader = literal.getReader();
  const first = await reader.read();
  show("literal", first);
  console.log(first.value!.buffer.byteLength, first.value!.byteOffset);
  show("literal end", await reader.read());

  // Every read has its own buffer, two parked ones too.
  let n = 0;
  const several = source(2, (c) => {
    n++;
    c.byobRequest.view.fill(n);
    c.byobRequest.respond(n % 2 ? 2 : 1);
  }).getReader();
  const reads = await Promise.all([several.read(), several.read(), several.read()]);
  reads.forEach((r, i) => show("several " + i, r));

  // Without a waiting read there is no request.
  let early: any = "not pulled";
  new ReadableStream(
    { type: "bytes", autoAllocateChunkSize: 4, pull(c: any) { early = c.byobRequest; } } as any,
    { highWaterMark: 1 },
  );
  await new Promise((done) => setTimeout(done, 5));
  console.log("no read", early);

  // An enqueued chunk is the read, whatever its size, and ends the request.
  let kept: any, view: any;
  const other = source(2, (c) => {
    kept = c.byobRequest;
    view = kept.view;
    c.enqueue(new Uint8Array([1, 2, 3]));
  }).getReader();
  show("enqueue", await other.read());
  console.log(view.byteLength, kept.view);
  try {
    kept.respond(1);
  } catch (e: any) {
    console.log(e.name, e.code);
  }

  // The request answered later, and with another view.
  show("later", await source(3, async (c) => {
    const request = c.byobRequest;
    await new Promise((done) => setTimeout(done, 2));
    request.view[0] = 9;
    request.respond(1);
  }).getReader().read());
  show("new view", await source(3, (c) => {
    const { buffer } = c.byobRequest.view;
    c.byobRequest.respondWithNewView(new Uint8Array(buffer.transfer(), 0, 2).fill(5));
  }).getReader().read());

  // The end of the source: close, then answer the request.
  show("close", await source(4, (c) => {
    c.close();
    console.log("closed", c.byobRequest !== null);
    c.byobRequest.respond(0);
  }).getReader().read());

  // Too many bytes, and none.
  show("refused", await source(4, (c) => {
    for (const bytes of [5, 0]) {
      try {
        c.byobRequest.respond(bytes);
      } catch (e: any) {
        console.log(bytes, e.name, e.code);
      }
    }
    c.byobRequest.respond(4);
  }).getReader().read());

  // A read(view) brings its own buffer.
  const byob = source(16, (c) => {
    console.log("byob", c.byobRequest.view.byteLength);
    c.byobRequest.view[0] = 3;
    c.byobRequest.respond(1);
  }).getReader({ mode: "byob" });
  show("byob", await byob.read(new Uint8Array(2)));

  // The request outlives a reader that was released: its bytes are for the next
  // read, of either kind, and an enqueued chunk ends it.
  const release = async (name: string, answer: (c: any) => void, next: (s: any) => Promise<any>) => {
    let controller: any;
    const stream = new ReadableStream({
      type: "bytes",
      autoAllocateChunkSize: 4,
      start(c: any) { controller = c; },
    } as any);
    const released = stream.getReader();
    const lost = released.read().catch((e: any) => e.code);
    released.releaseLock();
    console.log(name, await lost, controller.byobRequest?.view.byteLength);
    const read = next(stream);
    answer(controller);
    show(name, await read);
    console.log(controller.byobRequest);
  };
  const respond = (c: any) => {
    c.byobRequest.view.set([1, 2]);
    c.byobRequest.respond(2);
  };
  const plain = (s: any) => s.getReader().read();
  const viewed = (s: any) => s.getReader({ mode: "byob" }).read(new Uint8Array(3));
  await release("released, read", respond, plain);
  await release("released, read(view)", respond, viewed);
  await release("released, enqueue", (c) => c.enqueue(new Uint8Array([7])), plain);
  await release("released, enqueue, read(view)", (c) => c.enqueue(new Uint8Array([8])), viewed);

  // A size that may be more than the machine can allocate stops neither
  // releaseLock() nor close(). What the read gets depends on the machine.
  for (const end of ["releaseLock", "close"]) {
    let controller: any;
    const stream = new ReadableStream({
      type: "bytes",
      autoAllocateChunkSize: 2 ** 40,
      start(c: any) { controller = c; },
    } as any);
    const held = stream.getReader();
    const closed = held.closed.then(() => "closed", (e: any) => e.code);
    const read = held.read().then(() => "settled", () => "settled");
    try {
      if (end === "close") controller.close();
      else held.releaseLock();
      console.log(end, "ok", stream.locked);
    } catch (e: any) {
      console.log(end, e.name, e.message, stream.locked);
    }
    const late = new Promise((done) => setTimeout(done, 50, "waits"));
    console.log(end, await Promise.race([read, late]), await Promise.race([closed, late]));
    if (end === "close" || stream.locked) continue;
    controller.enqueue(new Uint8Array([6]));
    const next = stream.getReader().read();
    show("after " + end, await next);
  }

  // The other consumers of a stream read it the same way.
  const count = () => {
    let left = 3;
    return source(8, (c) => {
      const request = c.byobRequest;
      if (left === 0) {
        c.close();
        return request.respond(0);
      }
      request.view[0] = 64 + left--;
      request.respond(1);
    });
  };
  for await (const chunk of count() as any) console.log("for await", chunk[0], chunk.length);
  console.log("text", await new Response(count()).text());
  const written: number[] = [];
  await count().pipeTo(new WritableStream({ write(chunk) { written.push(...chunk); } }));
  console.log("pipeTo", written.join());
  const [a, b] = count().tee();
  console.log("tee", await new Response(a).text(), await new Response(b).text());

  // The option is read last, and only from a byte source.
  const order: string[] = [];
  const logged = (type: any) => new Proxy({ type, autoAllocateChunkSize: 1 } as any, {
    get(target, key) {
      order.push(String(key));
      return target[key];
    },
  });
  new ReadableStream(logged("bytes"));
  new ReadableStream(logged(undefined));
  console.log(order.join());
  try {
    source(0, () => {});
  } catch (e: any) {
    console.log(e.name, e.code, e.message);
  }
  console.log(source(undefined, () => {}) instanceof ReadableStream);
  console.log(source(2 ** 32, () => {}) instanceof ReadableStream);
  for (const size of [2 ** 53, 2 ** 64, 1e300]) {
    const read = source(size, (c) => c.byobRequest).getReader().read();
    console.log(size, await read.then(() => "read", (e: any) => e.name));
  }
}
main();
