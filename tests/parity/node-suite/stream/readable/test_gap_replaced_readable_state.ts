// A program can give a stream the `_readableState` of another one: every read
// then answers from that state. Next.js puts the buffered copy of a request's
// body back onto the request like this after its middleware has read it.
import http from "node:http";
import net from "node:net";
import { PassThrough, Readable, Writable, isDisturbed, isReadable } from "node:stream";

const replace = (base: any, stream: any) => {
  for (const key in stream) {
    let value = stream[key];
    if (typeof value === "function") value = value.bind(base);
    base[key] = value;
  }
  return base;
};
// Next's getCloneableBody.
const cloneable = (request: any) => {
  let buffered: any = null;
  const ended = new Promise((resolve) => request.on("end", resolve));
  return {
    async finalize() {
      if (!buffered) return;
      await ended;
      replace(request, buffered);
      buffered = request;
    },
    clone() {
      const input = buffered ?? request;
      const first = new PassThrough();
      const second = new Readable({ read() {} });
      input.on("data", (chunk: any) => { first.push(chunk); second.push(chunk); });
      input.on("end", () => { first.push(null); second.push(null); });
      buffered = second;
      return first;
    },
  };
};
const source = (...parts: any[]) => {
  const stream = new Readable({ read() {} });
  for (const part of parts) stream.push(part);
  stream.push(null);
  return stream;
};
const events = (stream: any) => new Promise<string>((resolve, reject) => {
  let text = "";
  stream.on("data", (chunk: any) => { text += chunk; });
  stream.on("end", () => resolve(text));
  stream.on("error", reject);
});
const iterate = async (stream: any) => {
  let text = "";
  for await (const chunk of stream) text += chunk;
  return text;
};
const read = async (stream: any) => {
  let text = "";
  for (let chunk; (chunk = stream.read()) !== null; ) text += chunk;
  return text;
};
const piped = (stream: any) => iterate(stream.pipe(new PassThrough()));
const used = async () => {
  const stream = source("old");
  await events(stream);
  return stream;
};
const show = async (label: string, run: () => any) => {
  let timer: any;
  const result = Promise.resolve().then(run).then((v) => JSON.stringify(v), (e) => `${e.name} ${e.message}`);
  const hang = new Promise<string>((resolve) => { timer = setTimeout(resolve, 2000, "HANGS"); });
  console.log(label, await Promise.race([result, hang]));
  clearTimeout(timer);
};

for (const [name, how] of Object.entries({ events, iterate, read, piped })) {
  await show(`${name}: fresh stream`, () => how(replace(new Readable({ read() {} }), source("new", "er"))));
  await show(`${name}: used stream`, async () => how(replace(await used(), source("new", "er"))));
  await show(`${name}: state alone`, async () => {
    const stream: any = await used();
    stream._readableState = (source("new", "er") as any)._readableState;
    return how(stream);
  });
}
await show("flags", async () => {
  const before: any = await used();
  const old = [before.readableEnded, before.readable, before.destroyed];
  const stream: any = replace(before, source("new"));
  const now = [stream.readableEnded, stream.readable, stream.destroyed, stream.readableLength, stream.readableFlowing];
  await events(stream);
  return [old, now, [stream.readableEnded, stream.readableLength]];
});
await show("encoding", async () => {
  const stream: any = new Readable({ read() {} });
  stream.setEncoding("hex");
  stream.push(Buffer.from([1, 254]));
  stream.push(null);
  return iterate(replace(await used(), stream));
});
await show("first owner goes on", async () => {
  const first = new Readable({ read() {} });
  const other: any = replace(await used(), first);
  const flowing = other.readableFlowing;
  setTimeout(() => { first.push("x"); first.push(null); }, 2);
  return [flowing, await iterate(first)];
});

// The flags stay with their state: another stream may hold it for a while.
const flags = (stream: any) => [stream.readable, stream.readableEnded, stream.readableFlowing, stream.readableLength, stream.destroyed];
await show("put back, unread", async () => {
  const stream: any = source("a", "b");
  const kept = stream._readableState;
  stream._readableState = (source() as any)._readableState;
  const between = flags(stream);
  stream._readableState = kept;
  return [between, flags(stream), await iterate(stream)];
});
await show("put back, other one read", async () => {
  const stream: any = source("a", "b");
  const kept = stream._readableState;
  stream._readableState = (source("x") as any)._readableState;
  const other = await events(stream);
  stream.removeAllListeners();
  stream._readableState = kept;
  return [other, flags(stream), await events(stream)];
});
await show("put back with a tick queued", async () => {
  const stream: any = source("a", "b");
  let text = "";
  stream.on("readable", () => { for (let chunk; (chunk = stream.read()) !== null; ) text += chunk; });
  const kept = stream._readableState;
  stream._readableState = (source("x") as any)._readableState;
  const length = stream.readableLength;
  stream._readableState = kept;
  await new Promise((resolve) => stream.on("end", resolve));
  return [length, text];
});
await show("swapped", async () => {
  const [one, two]: any[] = [await used(), source("b")];
  [one._readableState, two._readableState] = [two._readableState, one._readableState];
  return [flags(one), flags(two), await iterate(one)];
});
await show("swapped, both unread", async () => {
  const [one, two]: any[] = [source("a"), source("b")];
  two.setEncoding("hex");
  [one._readableState, two._readableState] = [two._readableState, one._readableState];
  return [one.readableEncoding, two.readableEncoding, await events(one), await events(two)];
});
const inside = async (read: (first: any, swap: () => void) => Promise<string>) => {
  const first: any = source("a", "b");
  const second: any = source("c", "d");
  return await read(first, () => { first._readableState = second._readableState; });
};
await show("in a data handler", () => inside(async (first, swap) => {
  let text = "";
  let ends = 0;
  first.on("data", (chunk: any) => { text += chunk; if (text === "a") swap(); });
  await new Promise<void>((resolve) => first.on("end", () => { ends++; resolve(); }));
  await new Promise((resolve) => setImmediate(resolve));
  return text + ends;
}));
await show("in a readable handler", () => inside(async (first, swap) => {
  let text = "";
  first.on("readable", () => {
    let chunk;
    while ((chunk = first.read(1)) !== null) { text += chunk; if (text === "a") swap(); }
  });
  await new Promise<void>((resolve) => first.on("end", () => resolve()));
  return text;
}));
await show("in for await", () => inside(async (first, swap) => {
  let text = "";
  for await (const chunk of first) { text += chunk; if (text === "a") swap(); }
  return text;
}));
await show("in for await, at the last chunk", () => inside(async (first, swap) => {
  let text = "";
  for await (const chunk of first) { text += chunk; if (text === "ab") swap(); }
  return text;
}));
await show("in an end handler", () => inside(async (first, swap) => {
  let text = "";
  first.on("data", (chunk: any) => { text += chunk; });
  first.once("end", () => { swap(); first.resume(); });
  await new Promise((resolve) => setTimeout(resolve, 20));
  return text;
}));
await show("the replaced state itself", async () => {
  const stream: any = await used();
  const kept = stream._readableState;
  stream._readableState = (source("x") as any)._readableState;
  return [stream.readableEnded, kept.ended, kept.endEmitted, stream._readableState.endEmitted];
});
await show("the first owner's queued tick", async () => {
  const [first, other]: any[] = [source("1", "2"), await used()];
  let text = "";
  first.on("data", (chunk: any) => { text += `first ${chunk} `; });
  other._readableState = first._readableState;
  other.on("data", (chunk: any) => { text += `other ${chunk} `; });
  await new Promise((resolve) => setTimeout(resolve, 5));
  return text;
});
await show("predicates", async () => {
  const stream: any = await used();
  const before = [isReadable(stream), isDisturbed(stream)];
  stream._readableState = (source("p") as any)._readableState;
  return [before, isReadable(stream), isDisturbed(stream)];
});
await show("a writable state", async () => {
  const stream: any = source("a");
  const writable: any = new Writable({ write: (_chunk, _encoding, done) => done() });
  stream._readableState = writable._writableState;
  const destroyed = stream.destroyed;
  writable.end("q");
  await new Promise((resolve) => writable.on("finish", resolve));
  const state = writable._writableState;
  return [destroyed, writable.writableEnded, writable.writableFinished, state.ended, state.finished];
});

// The stream's layout can change between two uses of the same state.
class Fields extends Readable {
  a = 1;
  kept: any = null;
  b = 2;
  _read() {}
}
const make = (own: boolean, ...parts: any[]) => {
  const stream: any = own ? new Fields() : new Readable({ read() {} });
  for (const part of parts) stream.push(part);
  stream.push(null);
  return stream;
};
for (const own of [false, true]) {
  const kind = own ? "subclass" : "plain";
  await show(`${kind}, a property added before and after`, async () => {
    const stream = make(own, "a");
    stream.kept = stream._readableState;
    const first = flags(stream);
    stream._readableState = make(own, "x", "y")._readableState;
    const second = flags(stream);
    stream.later = stream.kept;
    stream._readableState = stream.kept;
    return [first, second, flags(stream), await iterate(stream)];
  });
  await show(`${kind}, deleted and put back`, async () => {
    const stream = make(own, "a");
    const first = flags(stream);
    const kept = stream._readableState;
    delete stream._readableState;
    stream.kept = kept;
    stream.other = kept;
    stream._readableState = make(own, "x", "y")._readableState;
    return [first, flags(stream), await iterate(stream)];
  });
  await show(`${kind}, redefined`, async () => {
    const stream = make(own, "a");
    const first = flags(stream);
    const next = make(own, "x", "y")._readableState;
    Object.defineProperty(stream, "_readableState", { value: next, enumerable: false, configurable: true, writable: true });
    return [first, flags(stream), await events(stream)];
  });
  await show(`${kind}, many streams`, async () => {
    let text = "";
    for (let i = 0; i < 50; i++) {
      const stream = make(own, `${i}`, "-");
      if (i % 3 === 0) stream._readableState = make(!own, `n${i}`)._readableState;
      if (i % 3 === 1) stream[`extra${i % 2}`] = i;
      text += await read(stream);
    }
    return text;
  });
}

const ways: Record<string, (request: any) => any> = {
  "one pass": async (request) => {
    const body = cloneable(request);
    const seen = await iterate(body.clone());
    await body.finalize();
    return [seen.length, (await iterate(request)).length];
  },
  "two passes": async (request) => {
    const body = cloneable(request);
    const first = iterate(body.clone());
    const second = iterate(body.clone());
    await body.finalize();
    return [(await first).length, (await second).length, (await events(request)).length];
  },
  "finalized twice": async (request) => {
    const body = cloneable(request);
    body.clone().resume();
    await body.finalize();
    return (await piped(request)).length;
  },
  events: async (request) => {
    const body = cloneable(request);
    body.clone().resume();
    await body.finalize();
    return (await events(request)).slice(0, 5);
  },
};
const server = http.createServer(async (request, response) => {
  try {
    response.end(JSON.stringify(await ways[decodeURI(request.url!.slice(1))](request)));
  } catch (error: any) {
    response.end(`${error.name} ${error.message}`);
  }
});
const post = (path: string, body: string, late: boolean) => new Promise<string>((resolve) => {
  const socket = net.connect((server.address() as any).port, "127.0.0.1");
  let text = "";
  socket.on("data", (chunk) => { text += chunk; });
  socket.on("close", () => resolve(text.split("\r\n\r\n")[1]));
  const head = `POST /${encodeURI(path)} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: ${body.length}\r\n\r\n`;
  if (late) {
    socket.write(head);
    setTimeout(() => socket.write(body), 20);
  } else socket.write(head + body);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
for (const path of Object.keys(ways)) {
  for (const late of [false, true]) {
    await show(`${path}, small${late ? ", late" : ""}`, () => post(path, "hello", late));
    await show(`${path}, large${late ? ", late" : ""}`, () => post(path, "0123456789".repeat(25000), late));
  }
}
server.close();
