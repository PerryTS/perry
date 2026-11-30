// The global WebSocket as an EventTarget, against a local hand-rolled server:
// shape, URL normalization, subprotocol negotiation, open/message/close events
// through on* handlers and addEventListener together, send, a client close,
// a refused connection's error and close, and the constructor's errors.
import crypto from "node:crypto";
import net from "node:net";

const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

function frame(opcode: number, payload: Buffer): Buffer {
  return Buffer.concat([Buffer.from([0x80 | opcode, payload.length]), payload]);
}

// Client frames are masked and, here, always shorter than 126 bytes.
function readFrame(buf: Buffer): { opcode: number; payload: Buffer; size: number } | null {
  if (buf.length < 6) return null;
  const len = buf[1] & 0x7f;
  if (buf.length < 6 + len) return null;
  const mask = buf.subarray(2, 6);
  const payload = Buffer.alloc(len);
  for (let i = 0; i < len; i++) payload[i] = buf[6 + i] ^ mask[i % 4];
  return { opcode: buf[0] & 0x0f, payload, size: 6 + len };
}

const server = net.createServer((socket) => {
  let buf = Buffer.alloc(0);
  let upgraded = false;
  socket.on("data", (chunk: Buffer) => {
    buf = Buffer.concat([buf, chunk]);
    if (!upgraded) {
      const text = buf.toString("latin1");
      const end = text.indexOf("\r\n\r\n");
      if (end < 0) return;
      const key = /sec-websocket-key: *(.*)\r\n/i.exec(text)![1].trim();
      const offered = /sec-websocket-protocol: *(.*)\r\n/i.exec(text);
      const accept = crypto.createHash("sha1").update(key + GUID).digest("base64");
      const chosen = offered ? offered[1].split(",")[1].trim() : null;
      socket.write(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
          `Sec-WebSocket-Accept: ${accept}\r\n` +
          (chosen ? `Sec-WebSocket-Protocol: ${chosen}\r\n` : "") +
          "\r\n",
      );
      upgraded = true;
      buf = buf.subarray(end + 4);
      socket.write(frame(1, Buffer.from("welcome")));
    }
    for (let f = readFrame(buf); f; f = readFrame(buf)) {
      buf = buf.subarray(f.size);
      if (f.opcode === 1 && f.payload.toString() === "burst") {
        socket.write(Buffer.concat([frame(1, Buffer.from("one")), frame(1, Buffer.from("two"))]));
      } else if (f.opcode === 1) {
        socket.write(frame(1, Buffer.from("echo:" + f.payload.toString())));
      }
      if (f.opcode === 8) {
        socket.write(frame(8, f.payload));
        socket.end();
      }
    }
  });
});

function errors() {
  for (const [label, run] of [
    ["no url", () => new (WebSocket as any)()],
    ["relative", () => new WebSocket("/path")],
    ["scheme", () => new WebSocket("ftp://example.test/")],
    ["fragment", () => new WebSocket("ws://example.test/#x")],
    ["duplicate protocol", () => new WebSocket("ws://example.test/", ["a", "a"])],
    ["invalid protocol", () => new WebSocket("ws://example.test/", "a b")],
  ] as const) {
    try {
      run();
      console.log(label, "constructed");
    } catch (e: any) {
      console.log(label, e.name, e.message);
    }
  }
  try {
    Object.getOwnPropertyDescriptor(WebSocket.prototype, "readyState")!.get!.call({});
  } catch (e: any) {
    console.log("receiver", e.name, e.message);
  }
}

function closedEarly(port: number) {
  return new Promise<void>((resolve) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}/`);
    ws.onopen = () => console.log("early open");
    ws.onerror = (e) => console.log("early error", e.type, ws.readyState);
    ws.onclose = (e) => {
      console.log("early close", e.code, e.wasClean, ws.readyState);
      resolve();
    };
    ws.close();
    console.log("early close() returned");
  });
}

function refused(port: number) {
  return new Promise<void>((resolve) => {
    const Ctor = WebSocket;
    const ws = new Ctor(`ws://127.0.0.1:${port}/`);
    ws.onerror = (e) => console.log("refused error", e.type, ws.readyState);
    ws.onclose = (e) => {
      console.log("refused close", e.code, JSON.stringify(e.reason), e.wasClean, ws.readyState);
      resolve();
    };
  });
}

server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  errors();
  const ws = new WebSocket(`http://127.0.0.1:${port}/chat?room=1`, ["first", "second"]);
  console.log(ws instanceof WebSocket, ws instanceof EventTarget, Object.keys(ws).length);
  console.log(ws.url.replace(String(port), "PORT"), ws.readyState, JSON.stringify(ws.protocol), JSON.stringify(ws.extensions));
  console.log(typeof (ws as any).on, typeof (ws as any).ping, typeof (ws as any).terminate);
  try {
    ws.send("too early");
  } catch (e: any) {
    console.log("early send", e.name, e.message);
  }
  console.log("handlers", ws.onopen, ws.onmessage);
  const dropped = () => console.log("dropped handler ran");
  ws.onmessage = dropped;
  ws.onmessage = null;
  console.log("removed", ws.onmessage);
  ws.addEventListener("message", (e) => console.log("listener", (e as MessageEvent).data));
  let messages = 0;
  ws.onmessage = function (this: WebSocket, e) {
    console.log("onmessage", e.data, this === ws, e.target === ws, e instanceof MessageEvent, e.origin.replace(String(port), "PORT"));
    messages++;
    if (messages === 1) {
      ws.send("hello");
      ws.send(null as any);
    }
    if (messages === 3) ws.send("burst");
    if (messages === 4) ws.close(4000, "done");
  };
  ws.onopen = () => console.log("replaced open handler ran");
  ws.addEventListener("open", () => console.log("open listener"));
  ws.onopen = function (this: WebSocket, e) {
    console.log("open", e.type, this === ws, e.target === ws, ws.readyState, JSON.stringify(ws.protocol));
  };
  ws.onclose = (e) => {
    console.log("close", e instanceof CloseEvent, e.code, e.reason, e.wasClean, ws.readyState, messages);
    closedEarly(port)
      .then(() => {
        server.close();
        return refused(port);
      })
      .then(() => console.log("done"));
  };
  console.log("close after open is", typeof ws.close, ws.close.length, ws.send.length);
});
