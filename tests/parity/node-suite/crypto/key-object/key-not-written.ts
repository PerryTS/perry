// A KeyObject is an object, not the text or bytes of its key: what writes or
// compares bytes refuses one.
import * as crypto from "node:crypto";
import * as dgram from "node:dgram";
import * as fs from "node:fs";
import * as http from "node:http";
import * as net from "node:net";
import * as zlib from "node:zlib";
import { spawn, spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";

const { privateKey, publicKey } = crypto.generateKeyPairSync("ed25519");
const verifyKey = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" }).publicKey;
const secret = crypto.createSecretKey(Buffer.alloc(16, 1));
const algorithm = { name: "HMAC", hash: "SHA-256" };
const cryptoKey = await crypto.subtle.importKey("raw", Buffer.alloc(16, 1), algorithm, true, ["sign"]);
const keys: [string, any][] = [
  ["private", privateKey],
  ["public", publicKey],
  ["secret", secret],
  ["CryptoKey", cryptoKey],
];

const directory = fs.mkdtempSync(join(tmpdir(), "key-not-written-"));
const file = join(directory, "file");
const size = () => (fs.existsSync(file) ? fs.statSync(file).size : "no file");
const ignore = () => {};

function attempt(label: string, run: () => unknown): void {
  try {
    run();
    console.log(label, "accepted");
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}
async function attemptAsync(label: string, run: () => Promise<unknown>): Promise<void> {
  try {
    await run();
    console.log(label, "accepted");
  } catch (error: any) {
    console.log(label, "rejected", error.name, error.code, error.message);
  }
}

// Every chunk of a long iterable is written, also when memory is collected.
{
  const count = 100_005;
  function* chunks() {
    for (let i = 0; i < count; i++) yield "a";
  }
  async function* asyncChunks() {
    for (let i = 0; i < count; i++) yield "a";
  }
  for (const [name, source] of [["generator", chunks], ["async generator", asyncChunks]] as const) {
    const handle = await fs.promises.open(file, "w");
    await handle.writeFile(source() as any, { signal: new AbortController().signal });
    await handle.close();
    console.log(`${count} chunks of a ${name}:`, size());
  }
  fs.rmSync(file);
}

// FileHandle.write rejects for each wrong argument, and first for a closed handle.
{
  const handle: any = await fs.promises.open(file, "w");
  const bytes = Buffer.from("abc");
  const wrong: any[][] = [[5], [bytes, 10, 2], [bytes, "x"], [bytes, -1], [bytes, 1.5], [bytes, 0, 4], [bytes, { offset: 10 }]];
  for (const args of wrong) await attemptAsync("handle.write", () => handle.write(...args));
  const right: any[][] = [["abc"], [bytes], [bytes, null], [bytes, 1], [bytes, 0, 2], [bytes, { offset: 1 }], [Buffer.alloc(0), 1]];
  for (const args of right) console.log("handle.write", (await handle.write(...args)).bytesWritten);
  await handle.close();
  console.log("size", size());
  for (const data of [5, "abc", bytes]) {
    const error = await handle.write(data).catch((error: any) => error);
    console.log("handle.write after close()", error.code);
  }
  fs.rmSync(file);
}

for (const [kind, key] of keys) {
  console.log(kind);
  attempt("writeFileSync", () => fs.writeFileSync(file, key));
  attempt("appendFileSync", () => fs.appendFileSync(file, key));
  attempt("writeFile", () => fs.writeFile(file, key, ignore));
  attempt("appendFile", () => fs.appendFile(file, key, ignore));
  await attemptAsync("promises.writeFile", () => fs.promises.writeFile(file, key));
  await attemptAsync("promises.appendFile", () => fs.promises.appendFile(file, key));
  console.log("size", size());

  try {
    await fs.promises.writeFile(file, [key] as any);
    console.log("a list of keys accepted");
  } catch (error: any) {
    console.log("a list of keys", error.name, error.code);
  }
  console.log("size", size());

  const fd = fs.openSync(file, "w");
  attempt("writeSync", () => fs.writeSync(fd, key));
  attempt("write", () => fs.write(fd, key, ignore));
  fs.closeSync(fd);
  const handle = await fs.promises.open(file, "w");
  await attemptAsync("handle.write", () => handle.write(key));
  // The promise rejects; the call does not throw.
  attempt("handle.write, the call", () => void handle.write(key).catch(ignore));
  await attemptAsync("handle.writeFile", () => handle.writeFile(key));
  await attemptAsync("handle.appendFile", () => handle.appendFile(key));
  // The generator is closed, and closed before the promise rejects.
  for (const method of ["writeFile", "appendFile"] as const) {
    const events: string[] = [];
    async function* chunks() {
      try {
        yield "a";
        yield key;
      } finally {
        await null;
        events.push("closed");
      }
    }
    await handle[method](chunks()).catch((error: any) => events.push(error.code));
    console.log(`handle.${method}, a key in a generator`, events.join());
  }
  await handle.close();
  console.log("size", size());
  fs.rmSync(file);

  const socket: any = new net.Socket();
  socket.on("error", ignore);
  attempt("socket.write", () => socket.write(key));
  attempt("socket.end", () => socket.end(key));
  socket.destroy();

  const child: any = spawn("cat", [], { stdio: ["pipe", "ignore", "ignore"] });
  child.stdin.on("error", ignore);
  attempt("child.stdin.write", () => child.stdin.write(key));
  attempt("child.stdin.end", () => child.stdin.end(key));
  child.stdin.destroy();
  child.kill();

  attempt("spawnSync input", () => spawnSync("cat", [], { input: key }));

  const datagram = dgram.createSocket("udp4");
  attempt("dgram.send", () => datagram.send(key, 9, "127.0.0.1", ignore));
  attempt("dgram.send list", () => datagram.send([key], 9, "127.0.0.1", ignore));
  attempt("dgram.sendto", () => (datagram as any).sendto(key, 0, 0, 9, "127.0.0.1"));
  attempt("dgram.sendto list", () => (datagram as any).sendto([key], 0, 0, 9, "127.0.0.1"));
  datagram.close();

  attempt("gzipSync", () => zlib.gzipSync(key));
  attempt("crc32", () => zlib.crc32(key));
  attempt("verify signature", () => crypto.createVerify("sha256").update("a").verify(verifyKey, key));
  attempt("timingSafeEqual", () => crypto.timingSafeEqual(key, key));
}

const server = http.createServer((request, response) => {
  let received = 0;
  request.on("data", (chunk) => {
    received += chunk.length;
  });
  request.on("end", () => {
    console.log("request bytes", received);
    for (const [kind, key] of keys) attempt(`response.write ${kind}`, () => response.write(key));
    attempt("response.end", () => response.end(privateKey as any));
    response.end();
  });
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
await new Promise<void>((done) => {
  const { port } = server.address() as net.AddressInfo;
  const request = http.request({ port, host: "127.0.0.1", method: "POST" }, (response) => {
    let received = 0;
    response.on("data", (chunk) => {
      received += chunk.length;
    });
    response.on("end", () => {
      console.log("response bytes", received);
      done();
    });
  });
  for (const [kind, key] of keys) attempt(`request.write ${kind}`, () => request.write(key));
  attempt("request.end", () => request.end(privateKey as any));
  request.end();
});
server.close();

// A body and a Blob take the string of any object.
const echo = http.createServer((request, response) => {
  response.setHeader("content-type", String(request.headers["content-type"]));
  request.pipe(response);
});
await new Promise<void>((done) => echo.listen(0, "127.0.0.1", () => done()));
const url = `http://127.0.0.1:${(echo.address() as net.AddressInfo).port}/`;
for (const [kind, key] of keys) {
  const init = { method: "POST", body: key };
  const bodies: [string, Response | Request][] = [
    ["Response", new Response(key)],
    ["Request", new Request(url, init)],
    ["fetch", await fetch(url, init)],
    ["fetch, Request", await fetch(new Request(url, init))],
  ];
  for (const [name, body] of bodies) {
    console.log(name, kind, body.headers.get("content-type"), await body.text());
  }
  console.log("Blob", kind, await new Blob([key]).text(), await new File([key, "a"], "f").text());
}
echo.close();
fs.rmSync(directory, { recursive: true });
