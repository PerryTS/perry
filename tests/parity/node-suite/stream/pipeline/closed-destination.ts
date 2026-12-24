// pipeline() into a stream that is already finished or destroyed: a stream as
// the source is refused at once, an iterable fails when it writes. Node never
// settles for an iterable into a finished stream, so that pair is a unit test.
import { Duplex, PassThrough, Readable, Transform, Writable, pipeline } from "node:stream";
import { pipeline as pipelinePromise } from "node:stream/promises";

const wait = (ms = 20) => new Promise<string>((r) => setTimeout(r, ms, "never settled"));
const code = (e: any) => (e ? (e.code ?? e.message) : "no error");
const writable = (options: any = {}) =>
  new Writable({
    write(_c, _e, cb) {
      cb();
    },
    ...options,
  });
const source = () => Readable.from(["a", "b"]);

const callback = (stages: any[]) =>
  new Promise<string>((resolve) => {
    (pipeline as any)(...stages, (e: any) => resolve("callback " + code(e)));
  });
const promise = (stages: any[]) =>
  (pipelinePromise as any)(...stages).then(
    () => "resolved",
    (e: any) => "rejected " + code(e),
  );

async function show(name: string, start: () => Promise<string>) {
  let result: string;
  try {
    result = await Promise.race([start(), wait(100)]);
  } catch (e: any) {
    result = `threw ${e.name} ${e.code}: ${e.message}`;
  }
  console.log(name + ":", result);
}

const kinds: Record<string, () => any> = {
  writable: () => writable(),
  noClose: () => writable({ emitClose: false }),
  asyncFinal: () => writable({ final: (cb: any) => setTimeout(cb, 2) }),
  passThrough: () => new PassThrough().resume(),
  transform: () => new Transform({ transform: (c, _e, cb) => cb(null, c) }).resume(),
  duplex: () =>
    new Duplex({
      read() {
        this.push(null);
      },
      write: (_c, _e, cb) => cb(),
    }).resume(),
};
const states: Record<string, (s: any) => void> = {
  finished: (s) => s.end(),
  destroyed: (s) => s.destroy(),
  errored: (s) => s.on("error", () => {}).destroy(new Error("boom")),
};

async function main() {
  for (const state of Object.keys(states)) {
    for (const kind of Object.keys(kinds)) {
      const closed = async () => {
        const stream = kinds[kind]();
        states[state](stream);
        await wait();
        return stream;
      };
      const name = `${state} ${kind}`;
      await show(`${name}, callback`, async () => callback([source(), await closed()]));
      await show(`${name}, promise`, async () => promise([source(), await closed()]));
      if (state === "finished") continue;
      const gen = async function* () {
        yield "a";
      };
      await show(`${name}, generator, callback`, async () => callback([gen, await closed()]));
      await show(`${name}, generator, promise`, async () => promise([gen, await closed()]));
      await show(`${name}, array`, async () => promise([["a"], await closed()]));
    }
  }

  const destroyed = () => writable().destroy();
  await show("same turn", () => callback([source(), destroyed()]));
  await show("middle", () => callback([source(), new PassThrough().destroy(), writable()]));
  await show("last of three", () => callback([source(), new PassThrough(), destroyed()]));
  await show("generator, stream, closed", () =>
    promise([
      async function* () {
        yield "a";
      },
      new PassThrough(),
      destroyed(),
    ]),
  );
  await show("function before it", () =>
    callback([
      source(),
      async function* (s: any) {
        yield* s;
      },
      destroyed(),
    ]),
  );
  await show("generator without data", () => callback([async function* () {}, destroyed()]));
  await show("destroys itself", () =>
    promise([
      async function* () {
        yield "a";
        yield "b";
      },
      new Writable({
        write(_c, _e, cb) {
          this.destroy();
          cb();
        },
      }),
    ]),
  );
  // Not destroyed: the write fails, not pipeline().
  await show("autoDestroy: false", async () => {
    const stream = writable({ autoDestroy: false }).end();
    await wait();
    return callback([source(), stream]);
  });
  await show("ended, nobody reads", async () => {
    const stream = new PassThrough().end();
    await wait();
    const first = await callback([source(), stream]);
    await wait();
    let second = "accepted";
    try {
      pipeline(source(), stream, () => {});
    } catch (e: any) {
      second = "threw " + e.code;
    }
    return `${first}, then ${second}`;
  });
}

main();
