// Several next() at once on Readable.from(): the reads behind the end are done,
// also when their own answer comes after the stream closed. Of the reads that
// destroy() cuts, the first one rejects.
import { Readable } from "node:stream";

const wait = (ms: number, value?: any) => new Promise<any>((ok) => setTimeout(() => ok(value), ms));
const iterate = (stream: any) => stream[Symbol.asyncIterator]();
const reads = (iterator: any, count = 4) => Array.from({ length: count }, () => iterator.next());

const show = async (name: string, answers: Promise<any>[], stream: any) => {
  const settled = await Promise.allSettled(answers);
  const text = settled.map((answer: any) => {
    if (answer.status === "rejected") return answer.reason.code ?? answer.reason.message;
    return answer.value.done ? "done" : String(answer.value.value);
  });
  console.log(name, text.join(), stream.destroyed);
};

// Its next() answers after `delays`, in order: "a", and then the end.
const slow = (delays: number[], close?: () => any, late?: () => any) => ({
  [Symbol.asyncIterator]() {
    let asked = 0;
    const iterator: any = {
      async next() {
        const turn = asked++;
        await wait(delays[turn] ?? 1);
        if (turn > 1) late?.();
        return turn === 0 ? { value: "a", done: false } : { value: undefined, done: true };
      },
    };
    if (close) iterator.return = close;
    return iterator;
  },
});
const answersEnd = async () => ({ value: undefined, done: true });

const ends: [string, () => any][] = [
  ["iterator", () => slow([2, 5, 40, 60])],
  ["iterator with return()", () => slow([2, 5, 40, 60], answersEnd)],
  ["iterator out of order", () => slow([2, 40, 5, 6])],
  [
    "iterator that fails behind its end",
    () =>
      slow([2, 5, 40, 60], undefined, () => {
        throw new Error("late");
      }),
  ],
  [
    "async generator",
    async function* () {
      yield "a";
      await wait(3);
      yield "b";
    },
  ],
  [
    "generator",
    function* () {
      yield "a";
      yield "b";
    },
  ],
  ["array", () => ["a", "b"]],
  ["set", () => new Set(["a", "b"])],
  [
    "async generator that throws",
    async function* () {
      yield "a";
      throw new Error("bad");
    },
  ],
];
for (const [name, source] of ends) {
  const stream = Readable.from(source());
  await show(name, reads(iterate(stream)), stream);
}
{
  const stream = Readable.from(slow([2, 5, 40, 60]) as any);
  const iterator = iterate(stream);
  await show("return() behind the reads", [...reads(iterator, 3), iterator.return()], stream);
}
{
  const stream = Readable.from(slow([2, 5, 40, 60]) as any);
  const answers = reads(iterate(stream));
  await wait(20);
  stream.destroy();
  await show("destroy() behind the end", answers, stream);
}

// The source has not ended here.
for (const close of [undefined, answersEnd]) {
  for (const reason of [undefined, new Error("cut")]) {
    const stream = Readable.from(slow([2, 40, 60], close) as any);
    const events: string[] = [];
    for (const event of ["error", "end", "close"]) stream.on(event, () => events.push(event));
    const answers = reads(iterate(stream), 3);
    await wait(15);
    stream.destroy(reason);
    await show(`destroy(${reason ?? ""})${close ? " with return()" : ""}`, answers, stream);
    await wait(5);
    console.log(events.join());
  }
}

// destroy() waits for a generator that runs. The end that it reaches then is
// one, and a chunk that it yields then is dropped.
const running: [string, (gate: Promise<void>) => any][] = [
  [
    "ends",
    async function* (gate) {
      yield "a";
      await gate;
    },
  ],
  [
    "yields",
    async function* (gate) {
      yield "a";
      await gate;
      yield "b";
      yield "c";
    },
  ],
];
for (const [name, source] of running) {
  for (const count of [1, 3]) {
    for (const reason of [undefined, new Error("cut")]) {
      let open = () => {};
      const stream = Readable.from(source(new Promise<void>((ok) => (open = ok))));
      stream.on("error", () => {});
      const iterator = iterate(stream);
      await iterator.next();
      const answers = reads(iterator, count);
      await wait(5);
      stream.destroy(reason);
      open();
      await show(`generator that ${name}, destroy(${reason ?? ""})`, answers, stream);
    }
  }
}
