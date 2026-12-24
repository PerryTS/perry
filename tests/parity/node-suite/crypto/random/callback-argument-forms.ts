// `randomFill` and `randomInt` find their callback among the arguments: every
// form, called directly, through a variable and through `promisify`.
import * as crypto from "node:crypto";
import { randomFill, randomInt } from "node:crypto";
import { promisify } from "node:util";

const describe = (value: any) =>
  value === null || value === undefined ? String(value) : ArrayBuffer.isView(value) || value instanceof ArrayBuffer ? "bytes " + value.byteLength : typeof value;

/** One line: what the call returned and what the callback got. */
function run(name: string, call: (callback: any) => any): Promise<void> {
  return new Promise((resolve) => {
    let line = "the callback never ran";
    const finish = () => { console.log(name + ":", line); resolve(); };
    const guard = setTimeout(finish, 2000);
    let returned: any;
    try {
      returned = call((...args: any[]) => {
        clearTimeout(guard);
        line = "returned " + describe(returned) + ", callback(" + args.map(describe).join(", ") + ")";
        finish();
      });
    } catch (error: any) {
      clearTimeout(guard);
      line = error.name + " " + error.code + " " + error.message;
      finish();
    }
  });
}

await run("crypto.randomFill(buf, cb)", (cb) => crypto.randomFill(Buffer.alloc(8), cb));
await run("crypto.randomFill(buf, offset, cb)", (cb) => crypto.randomFill(Buffer.alloc(8), 2, cb));
await run("crypto.randomFill(buf, offset, size, cb)", (cb) => crypto.randomFill(Buffer.alloc(8), 2, 4, cb));
await run("crypto.randomFill(buf, offset, undefined, cb)", (cb) => crypto.randomFill(Buffer.alloc(8), 2, undefined as any, cb));
await run("randomFill(u32, cb)", (cb) => randomFill(new Uint32Array(3), cb));
await run("randomFill(arraybuffer, cb)", (cb) => randomFill(new ArrayBuffer(5), cb));
await run("crypto.randomInt(max, cb)", (cb) => crypto.randomInt(5, cb));
await run("crypto.randomInt(min, max, cb)", (cb) => crypto.randomInt(2, 5, cb));
await run("randomInt(max, cb)", (cb) => randomInt(5, cb));
await run("randomInt(min, max, cb)", (cb) => randomInt(2, 5, cb));
await run("randomInt(max, undefined, cb)", (cb) => (randomInt as any)(5, undefined, cb) !== undefined && cb("a number"));

const fill: any = crypto.randomFill;
const int: any = crypto.randomInt;
await run("captured randomFill(buf, cb)", (cb) => fill(Buffer.alloc(8), cb));
await run("captured randomFill(buf, offset, cb)", (cb) => fill(Buffer.alloc(8), 2, cb));
await run("captured randomFill(buf, offset, size, cb)", (cb) => fill(Buffer.alloc(8), 2, 4, cb));
await run("captured randomInt(max, cb)", (cb) => int(5, cb));
await run("captured randomInt(min, max, cb)", (cb) => int(2, 5, cb));
await run("promisify(randomFill)(buf)", (cb) => { promisify(fill)(Buffer.alloc(8)).then((v: any) => cb(v)); });
await run("promisify(randomFill)(buf, offset, size)", (cb) => { promisify(fill)(Buffer.alloc(8), 2, 4).then((v: any) => cb(v)); });
await run("promisify(randomInt)(max)", (cb) => { promisify(int)(5).then((v: any) => cb(v)); });
await run("promisify(randomInt)(min, max)", (cb) => { promisify(int)(2, 5).then((v: any) => cb(v)); });

// Only the named part of the buffer is filled.
for (const f of [crypto.randomFill, fill]) {
  const buf = Buffer.alloc(64);
  await new Promise<void>((resolve) => f(buf, 16, 32, (error: any, same: any) => {
    const zero = (part: Buffer) => part.every((byte) => byte === 0);
    console.log("part:", error, same === buf, zero(buf.subarray(0, 16)), zero(buf.subarray(16, 48)), zero(buf.subarray(48)));
    resolve();
  }));
}

// The results stay in their range, with and without `min`.
const seen = new Set<number>();
for (let i = 0; i < 200; i++) {
  seen.add(await new Promise<number>((resolve) => crypto.randomInt(3, (_: any, n: number) => resolve(n))));
  seen.add(await new Promise<number>((resolve) => crypto.randomInt(10, 13, (_: any, n: number) => resolve(n))));
}
console.log("values:", [...seen].sort((a, b) => a - b).join(","));

// No callback, or arguments of another type.
const cb = () => {};
const noCallback: any[] = [undefined, null, 1, {}];
for (const bad of noCallback) {
  const name = String(bad);
  await run("randomFill(buf, " + name + ")", () => (randomFill as any)(Buffer.alloc(4), bad));
  await run("randomFill(buf, 0, " + name + ")", () => (randomFill as any)(Buffer.alloc(4), 0, bad));
  await run("randomFill(buf, 0, 1, " + name + ")", () => (randomFill as any)(Buffer.alloc(4), 0, 1, bad));
  await run("captured randomFill(buf, " + name + ")", () => fill(Buffer.alloc(4), bad));
}
for (const bad of [null, 1, {}] as any[]) {
  await run("randomInt(1, 5, " + String(bad) + ")", () => (randomInt as any)(1, 5, bad));
  await run("randomInt(5, " + String(bad) + ")", () => (randomInt as any)(5, bad));
}
await run("randomFill()", () => (randomFill as any)());
await run("randomFill(1, cb)", () => (randomFill as any)(1, cb));
await run("randomFill(buf, undefined, cb)", () => (randomFill as any)(Buffer.alloc(4), undefined, cb));
await run("randomFill(buf, 9, cb)", () => randomFill(Buffer.alloc(4), 9, cb));
await run("randomFill(buf, 1, 9, cb)", () => randomFill(Buffer.alloc(4), 1, 9, cb));
await run("randomFill(buf, '1', cb)", () => (randomFill as any)(Buffer.alloc(4), "1", cb));
await run("randomInt('5', cb)", () => (randomInt as any)("5", cb));
await run("randomInt(1.5, cb)", () => randomInt(1.5, cb));
await run("randomInt(0, cb)", () => randomInt(0, cb));
await run("randomInt(5, 5, cb)", () => randomInt(5, 5, cb));
await run("randomInt(cb)", () => (randomInt as any)(cb));
await run("randomInt()", () => (randomInt as any)());
await run("randomInt(2 ** 53)", () => randomInt(2 ** 53));
console.log("without a callback:", typeof randomInt(5), typeof randomInt(1, 5), typeof (randomInt as any)(5, undefined), typeof (randomInt as any)(1, 5, undefined));
