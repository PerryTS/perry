// `writeHead` sends the fields that its object has at that moment, in order,
// whichever way they got there.
import * as http from "node:http";
import * as net from "node:net";

type Fields = Record<string, string | number | string[] | undefined>;
const base = (): Fields => ({ "Content-Type": "text/plain", "Content-Length": 2 });

const makers: Record<string, (on: boolean) => Fields> = {
  literal: () => base(),
  "later or not": (on) => {
    const fields: Fields = { "Content-Type": "text/plain", "Content-Length": 2 };
    if (on) fields.ETag = '"1"';
    return fields;
  },
  "two later, second first": (on) => {
    const fields: Fields = { "Content-Length": 2 };
    if (on) fields["X-B"] = "b";
    fields["X-A"] = "a";
    if (!on) fields["X-B"] = "b";
    return fields;
  },
  "any name": (on) => {
    const fields: Fields = { "Content-Length": 2 };
    if (on) fields.ETag = '"1"';
    for (const name of ["X-One", "X-Two", "X-Three"].slice(on ? 1 : 0)) fields[name] = name.length;
    return fields;
  },
  deleted: (on) => {
    const fields: Fields = { "X-Gone": "x", "Content-Length": 2 };
    if (on) fields.ETag = '"1"';
    delete fields["X-Gone"];
    return fields;
  },
  "deleted and back": (on) => {
    const fields: Fields = { "X-Back": "x", "Content-Length": 2 };
    delete fields["X-Back"];
    if (on) fields["X-Back"] = "y";
    return fields;
  },
  hidden: (on) => {
    const fields: Fields = { "Content-Length": 2 };
    if (on) fields.ETag = '"1"';
    Object.defineProperty(fields, "X-Hidden", { value: "h", enumerable: false });
    return fields;
  },
  getter: (on) => {
    const fields: Fields = { "Content-Length": 2 };
    if (on) fields.ETag = '"1"';
    Object.defineProperty(fields, "X-Get", { get: () => "got", enumerable: true });
    return fields;
  },
  frozen: (on) => {
    const fields: Fields = { "Content-Length": 2 };
    if (on) fields.ETag = '"1"';
    return Object.freeze(fields);
  },
  list: (on) => {
    const fields: Fields = { "Content-Length": 2 };
    if (on) fields["Set-Cookie"] = ["a=1", "b=2"];
    return fields;
  },
};

const server = http.createServer((req, res) => {
  const [, name, on] = decodeURIComponent(req.url!).split("/");
  res.writeHead(200, makers[name](on === "true") as http.OutgoingHttpHeaders);
  res.end(on === "true" ? "ok" : Buffer.from("ok"));
});

function ask(port: number, path: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const socket = net.connect(port, "127.0.0.1", () =>
      socket.write(`GET /${encodeURIComponent(path)} HTTP/1.1\r\nHost: x\r\n\r\n`),
    );
    let all = "";
    socket.on("data", (part: Buffer) => {
      all += part.toString("latin1");
      if (!all.endsWith("\r\n\r\nok")) return;
      socket.destroy();
      resolve(all.replace(/Date: [^\r]*/, "Date: x").split("\r\n").join(" | "));
    });
    socket.on("error", reject);
  });
}

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as net.AddressInfo;
  for (const name of Object.keys(makers)) {
    for (const on of [true, false, true]) console.log(name, on, await ask(port, `${name}/${on}`));
  }
  server.close();
});
