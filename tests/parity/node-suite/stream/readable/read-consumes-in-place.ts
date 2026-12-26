import { Readable } from "node:stream";

// read() takes from the front of the buffer: every chunk it returns and every
// readableLength, across chunk boundaries, unshift, push while reading,
// setEncoding, EOF remainders, read(0) and object mode.

function show(c: any): string {
  if (c === null) return "null";
  if (typeof c === "string") return "s:" + c;
  if (Buffer.isBuffer(c)) return "b:" + c.toString("latin1");
  return "o:" + JSON.stringify(c);
}

function step(name: string, r: Readable, n?: number) {
  const c = n === undefined ? r.read() : r.read(n);
  console.log(name, n, show(c), r.readableLength);
  return c;
}

async function sizedCase() {
  const bytes = new Readable({ read() {} });
  for (const s of ["abcde", "fg", "", "hijklmnop", "q", "rstuvwxyz"]) bytes.push(Buffer.from(s));
  for (const n of [0, 2, 3, 1, 4]) step("bytes", bytes, n);
  bytes.unshift(Buffer.from("12345"));
  for (const n of [2, 6, 0]) step("unshift", bytes, n);
  bytes.push("more");
  step("head", bytes);
  step("over", bytes, 100);
  bytes.push(null);
  step("eof", bytes, 3);
  step("eof", bytes, 100);
  step("eof", bytes);
  bytes.on("end", () => console.log("bytes end"));
  await new Promise((done) => bytes.on("end", done));
}

async function loopCase() {
  const source = Buffer.from("0123456789");
  const big = new Readable({ read() {} });
  big.push(source);
  big.push(null);
  const loop = () => {
    let c;
    while ((c = big.read(3)) !== null) console.log("loop", show(c), big.readableLength);
  };
  big.on("readable", loop);
  big.on("end", () => console.log("big end", source.toString()));
  await new Promise((done) => big.on("end", done));
}

async function slowCase() {
  let pushed = 0;
  const slow = new Readable({
    highWaterMark: 6,
    read() {
      const i = pushed++;
      process.nextTick(() => this.push(i < 6 ? Buffer.from("x" + i + "yz") : null));
    },
  });
  slow.on("readable", () => {
    let c;
    while ((c = slow.read(5)) !== null) console.log("slow", show(c), slow.readableLength);
  });
  slow.on("end", () => console.log("slow end"));
  await new Promise((done) => slow.on("end", done));
}

async function textCase() {
  const text = new Readable({ read() {} });
  text.push(Buffer.from("hello "));
  text.push(Buffer.from("world"));
  text.setEncoding("utf8");
  text.push(Buffer.from("ab"));
  text.push(Buffer.from("cd!"));
  step("text", text, 0);
  step("text", text);
  text.push("tail");
  text.push(null);
  step("text", text);
  step("text", text);
}

async function objectsCase() {
  const objects = new Readable({ objectMode: true, read() {} });
  for (let i = 0; i < 5; i++) objects.push({ i });
  step("obj", objects, 0);
  step("obj", objects);
  step("obj", objects, 7);
  objects.unshift({ i: "u" });
  step("obj", objects);
  objects.push({ i: 5 });
  objects.push(null);
  for (let k = 0; k < 6; k++) step("obj", objects);
  objects.on("end", () => console.log("objects end"));
  await new Promise((done) => objects.on("end", done));
}

async function reenterCase() {
  const reenter = new Readable({ objectMode: true, read() {} });
  for (let i = 0; i < 4; i++) reenter.push(i);
  let turns = 0;
  reenter.on("readable", () => {
    let c;
    while ((c = reenter.read()) !== null) {
      console.log("reenter", c, reenter.readableLength);
      if (turns++ === 1) {
        reenter.unshift(100);
        reenter.push(200);
        reenter.push(null);
      }
    }
  });
  reenter.on("end", () => console.log("reenter end"));
  await new Promise((done) => reenter.on("end", done));
}

async function cutCase() {
  const cut = new Readable({ read() {} });
  cut.push("abcdefgh");
  cut.on("readable", () => {
    console.log("cut", show(cut.read(3)), cut.readableLength);
    cut.destroy();
  });
  cut.on("close", () => console.log("cut close", cut.readableLength));
  await new Promise((done) => cut.on("close", done));
}

(async () => {
  await sizedCase();
  await loopCase();
  await slowCase();
  await textCase();
  await objectsCase();
  await reenterCase();
  await cutCase();
})();
