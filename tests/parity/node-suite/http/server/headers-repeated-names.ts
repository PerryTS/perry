// `req.headers` of requests that send the same names again and again: every
// request has an object of its own, with its own values, and a program that
// changes one, or changes how they are made, sees that and nothing else.
import * as http from "node:http";
import * as net from "node:net";

const say = (name: string, req: http.IncomingMessage) =>
  console.log(`${name}: ${JSON.stringify(req.headers)} [${Object.keys(req.headers).join()}]`);
const common = (n: number): [string, string][] => [
  ["Host", `h${n}`],
  ["User-Agent", `agent ${n} ` + "u".repeat(n * 7)],
  ["ACCEPT", n % 2 ? "" : "text/html"],
  ["x-own", String(n)],
];
type Step = [string, [string, string][], ((req: any) => void)?];
const steps: Step[] = [];
for (let n = 0; n < 5; n++) steps.push([`same ${n}`, common(n)]);

let first: any;
steps.push(
  ["changed", common(5), (req) => {
    first = req.headers;
    first.host = "changed";
    first["x-own"] = { deep: 1 };
    delete first.accept;
    first.added = 1;
    console.log(`same object ${req.headers === first}`);
  }],
  ["after the change", common(6), () => console.log(`first ${JSON.stringify(first)}`)],
  ["frozen", common(7), (req) => Object.freeze(req.headers)],
  ["after frozen", common(8), (req) => {
    req.headers.host = "free";
    console.log(`frozen ${Object.isFrozen(req.headers)} ${JSON.stringify(Object.getOwnPropertyDescriptor(req.headers, "host"))}`);
  }],
  ["prototype", common(9), (req) => {
    const h = req.headers;
    console.log(`proto ${Object.getPrototypeOf(h) === Object.prototype} ${"toString" in h} ${h.missing}`);
  }],
  ["one name less", common(10).slice(0, 3)],
  ["other order", common(11).reverse()],
  ["other case", common(12).map(([k, v]) => [k.toLowerCase(), v])],
);
const kinds: [string, [string, string][]][] = [
  ["twice", [["Host", "a"], ["X-A", "1"], ["x-a", "2"], ["User-Agent", "a"], ["user-agent", "b"], ["Cookie", "c=1"], ["cookie", "d=2"]]],
  ["set-cookie", [["Host", "a"], ["Set-Cookie", "a=1"], ["Set-Cookie", "b=2"]]],
  ["one set-cookie", [["Host", "a"], ["Set-Cookie", "a=1"]]],
  ["number names", [["Host", "a"], ["b", "x"], ["10", "ten"], ["2", "two"]]],
  ["__proto__", [["Host", "a"], ["__proto__", "x"], ["constructor", "y"], ["toString", "z"]]],
  ["latin1", [["Host", "a"], ["X-Text", "caf\u00e9"]]],
  ["many", [["Host", "a"], ...Array.from({ length: 40 }, (_, i): [string, string] => [`X-${i}`, `v${i}`])]],
];
for (const [name, list] of kinds)
  for (let n = 0; n < 3; n++) steps.push([`${name} ${n}`, list.map(([k, v]) => [k, v && v + n])]);
// More lists of names than are kept, twice.
for (let n = 0; n < 24; n++) steps.push([`list ${n}`, [["Host", `${n}`], [`X-L${n % 12}`, `${n}`]]]);

steps.push(["own headers", common(13), (req) => { req.headers = { mine: 1 }; }], ["and back", common(14)]);

let at = 0;
const server = http.createServer((req, res) => {
  const [name, , look] = steps[at++];
  look?.(req);
  say(name, req);
  res.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  const send = () => {
    if (at === steps.length) {
      socket.end();
      server.close();
      return;
    }
    const head = steps[at][1].map(([k, v]) => `${k}: ${v}\r\n`).join("");
    socket.write(`GET / HTTP/1.1\r\n${head}\r\n`, "latin1");
  };
  socket.on("connect", send);
  socket.on("data", send);
  socket.on("close", () => {
    if (at < steps.length) console.log(`closed at ${steps[at - 1]?.[0]}`);
    server.close();
  });
  socket.setTimeout(10_000, () => {
    console.log(`no answer to ${steps[at]?.[0]}`);
    process.exit(1);
  });
});
