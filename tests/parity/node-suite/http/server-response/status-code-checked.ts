import { createServer, get, IncomingMessage, ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

// The head takes `statusCode | 0`, from 100 to 999, and refuses any other.
const values: any[] = [
  "404", 200.7, 999, 4294967496, "abc", "", "200x", -1, 0, 99, 1000, 1e9, NaN,
  undefined, null, true, {}, [201], 404n, Symbol("s"),
];
const describe = (error: any) => [error.name, error.code, error.message].join(" ");
let status: any;
let answer: (res: ServerResponse) => void = () => {};
const server = createServer((_req, res) => {
  try {
    answer(res);
  } catch (error) {
    console.log("  threw", describe(error), res.headersSent, res.writableEnded);
    res.statusCode = 500;
    res.end("refused");
  }
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address() as AddressInfo;

function show(name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    get({ port, host: "127.0.0.1" }, (res) => {
      let body = "";
      res.setEncoding("utf8");
      res.on("data", (chunk) => { body += chunk; });
      res.on("end", () => {
        console.log("  " + name, res.statusCode, res.statusMessage, JSON.stringify(body));
        resolve();
      });
    }).on("error", reject);
  });
}

for (status of values) {
  console.log(typeof status, String(status));
  answer = (res) => {
    res.statusCode = status;
    res.end("body");
    console.log("  now", typeof res.statusCode, String(res.statusCode));
  };
  await show("end");
  answer = (res) => {
    try {
      res.writeHead(status);
    } catch (error) {
      // The failed call left the head open, with its status.
      console.log("  kept", res.statusCode, res.statusMessage, res.headersSent);
      throw error;
    }
    res.end("body");
  };
  await show("writeHead");
}
status = 1000;
answer = (res) => {
  res.statusCode = status;
  res.write("body");
  res.end();
};
await show("write");
answer = (res) => {
  res.statusCode = status;
  res.flushHeaders();
  res.end();
};
await show("flushHeaders");
answer = (res) => {
  // A replaced `writeHead` gets the value as it is, and may mend it.
  const writeHead = res.writeHead;
  res.writeHead = function (this: ServerResponse, code: any) {
    console.log("  replaced", typeof code, String(code));
    return writeHead.call(this, 299);
  } as any;
  res.statusCode = status;
  res.end("mended");
};
await show("replaced");
for (status of [404n, "404", Symbol("s")] as any[]) await show("replaced");
const ways: Record<string, (res: ServerResponse) => void> = {
  end: (res) => { res.end("body"); },
  write: (res) => { res.write("body"); res.end(); },
  flushHeaders: (res) => { res.flushHeaders(); res.end("body"); },
};
for (const way of Object.keys(ways)) {
  // An object is converted once.
  let calls = 0;
  answer = (res) => {
    (res as any).statusCode = { valueOf: () => (++calls === 1 ? 201 : 404) };
    ways[way](res);
  };
  await show(way);
  console.log("  conversions", calls);
}
server.close();

const alone = new ServerResponse(new IncomingMessage(null as any));
alone.statusCode = 1000;
try {
  alone.end();
} catch (error) {
  console.log("alone", describe(error));
}
// Also one without a connection calls a replaced `writeHead`.
const mended = new ServerResponse(new IncomingMessage(null as any));
const writeHead = mended.writeHead;
mended.writeHead = function (this: ServerResponse, code: any) {
  console.log("alone replaced", code);
  return writeHead.call(this, 201);
} as any;
mended.statusCode = 1000;
mended.end("body");
console.log("alone", mended.statusCode, mended.statusMessage, mended.headersSent);
