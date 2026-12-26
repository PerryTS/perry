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

// destroy() closes the stream two ticks after the source's return() answered.
// The end that the source gives before that is the end of the stream.
const returns: [string, any][] = [
  ["at once", answersEnd],
  ["an object", () => ({ value: undefined, done: true })],
  ["late", () => wait(20, { value: undefined, done: true })],
  ["missing", undefined],
];
const moments: [string, (open: () => void, destroy: () => void) => void][] = [
  ["before destroy()", (open, destroy) => (open(), destroy())],
  ["in its tick", (open, destroy) => (destroy(), open())],
  ["10 ms later", (open, destroy) => (destroy(), setTimeout(open, 10))],
  ["40 ms later", (open, destroy) => (destroy(), setTimeout(open, 40))],
];
for (const [name, close] of returns) {
  for (const [when, act] of moments) {
    for (const count of [1, 3]) {
      for (const reason of [undefined, new Error("cut")]) {
        let open = () => {};
        const gate = new Promise<void>((ok) => (open = ok));
        let asked = 0;
        const source: any = {
          [Symbol.asyncIterator]: () => source,
          async next() {
            if (asked++ === 0) return { value: "a", done: false };
            await gate;
            return { value: undefined, done: true };
          },
        };
        if (close) source.return = close;
        const stream = Readable.from(source);
        stream.on("error", () => {});
        const iterator = iterate(stream);
        await iterator.next();
        const answers = reads(iterator, count);
        await wait(3);
        act(open, () => stream.destroy(reason));
        await show(`return() ${name}, end ${when}, destroy(${reason ?? ""})`, answers, stream);
      }
    }
  }
}

// A stream made of another one: its return() waits for the read that runs.
const wraps: [string, (from: Readable) => any][] = [
  ["map", (from) => (from as any).map((chunk: string) => chunk)],
  ["take", (from) => (from as any).take(5)],
  ["from", (from) => Readable.from(from)],
];
for (const [name, wrap] of wraps) {
  for (const more of [false, true]) {
    for (const [when, act] of moments.slice(0, 3)) {
      let open = () => {};
      const gate = new Promise<void>((ok) => (open = ok));
      const from = Readable.from((async function* () {
        yield "a";
        await gate;
        if (more) yield "b";
      })());
      const stream = wrap(from);
      const iterator = iterate(stream);
      await iterator.next();
      const answers = reads(iterator, 3);
      await wait(3);
      act(open, () => stream.destroy());
      await show(`${name}, ${more ? "chunk" : "end"} ${when}`, answers, stream);
    }
  }
}

// A source that answers no more: the close of the stream ends its reads.
for (const [name, wrap] of [["plain", (from: Readable) => from], ...wraps] as typeof wraps) {
  for (const reason of [undefined, new Error("cut")]) {
    let asked = 0;
    const source: any = {
      [Symbol.asyncIterator]: () => source,
      next: () => asked++ === 0 ? Promise.resolve({ value: "a", done: false }) : new Promise(() => {}),
      return: answersEnd,
    };
    const from = Readable.from(source);
    from.on("error", () => {});
    const stream = wrap(from);
    stream.on("error", () => {});
    const iterator = iterate(stream);
    await iterator.next();
    const answers = reads(iterator, 3);
    await wait(3);
    from.destroy(reason);
    await show(`${name}, no answer, destroy(${reason ?? ""})`, answers, stream);
  }
}

// return() waits for the read that runs, and a next() behind it is done.
for (const [name, wrap] of [["plain", (from: Readable) => from], ...wraps] as typeof wraps) {
  for (const last of ["chunk", "end", "error"]) {
    let asked = 0;
    const source: any = {
      [Symbol.asyncIterator]: () => source,
      async next() {
        const turn = asked++;
        await wait(5);
        if (turn > 0 && last === "error") throw new Error("late");
        return { value: String(turn), done: turn > 0 && last === "end" };
      },
      return: answersEnd,
    };
    const stream = wrap(Readable.from(source));
    const iterator = iterate(stream);
    await iterator.next();
    const order: string[] = [];
    const calls = [iterator.next(), iterator.return(), iterator.next(), iterator.return(), iterator.next()];
    calls.forEach((call, at) => call.then(() => order.push(`${at}`), () => order.push(`${at}!`)));
    await show(`${name}, return() behind a read, then ${last}`, calls, stream);
    console.log(order.join());
  }
}

// The return() of an iterator that read nothing waits for no other one.
{
  let open = () => {};
  const gate = new Promise<void>((ok) => (open = ok));
  const stream = Readable.from((async function* () {
    await gate;
    yield "a";
  })());
  const running = iterate(stream).next();
  const second = iterate(stream);
  const answer = await Promise.race([second.return(), wait(20, "waits")]);
  console.log("second iterator", answer.done ?? answer, stream.destroyed);
  open();
  await show("first iterator", [running], stream);
}

// push() from outside ends the reads of a source that has not answered, and its
// late answer changes nothing.
for (const [name, wrap] of [["plain", (from: Readable) => from], ...wraps] as typeof wraps) {
  for (const answer of ["none", "late chunk", "late error"]) {
    for (const chunks of [[null], ["b", null]]) {
      for (const leaves of [false, true]) {
        let asked = 0;
        const source: any = {
          [Symbol.asyncIterator]: () => source,
          async next() {
            if (asked++ === 0) return { value: "a", done: false };
            await (answer === "none" ? new Promise(() => {}) : wait(10));
            if (answer === "late error") throw new Error("late");
            return { value: "z", done: false };
          },
          return: answersEnd,
        };
        const from = Readable.from(source);
        from.on("error", () => {});
        const stream = wrap(from);
        const iterator = iterate(stream);
        await iterator.next();
        const answers = reads(iterator, 2);
        await wait(3);
        if (leaves) answers.push(iterator.return());
        for (const chunk of chunks) from.push(chunk);
        const label = `${name}, push ${chunks}, answer ${answer}, ${leaves ? "return()" : "stays"}`;
        await show(label, answers, stream);
        await wait(12);
      }
    }
  }
}

// A return() asked together with the reads leaves the chunks behind them.
const filled: [string, () => Readable][] = [
  ["array", () => Readable.from(["a", "b", "c"])],
  ["generator", () => Readable.from((async function* () { yield "a"; await wait(2); yield "b"; yield "c"; })())],
  ["map", () => (Readable.from(["a", "b", "c"]) as any).map((chunk: string) => chunk)],
  ["pushed", () => {
    const stream = new Readable({ objectMode: true, read() {} });
    for (const chunk of ["a", "b", "c", null]) stream.push(chunk);
    return stream;
  }],
];
for (const [name, make] of filled) {
  for (const count of [1, 2]) {
    const stream = make();
    const iterator: any = stream.iterator({ destroyOnReturn: false });
    await show(`${name}, ${count} read and return()`, [...reads(iterator, count), iterator.return()], stream);
    const rest: string[] = [];
    for await (const chunk of stream) rest.push(chunk);
    console.log("rest", rest.join());
  }
}

// Two iterators wait when destroy() cuts the stream: each one learns of it.
for (const reason of [undefined, new Error("cut")]) {
  const source: any = {
    [Symbol.asyncIterator]: () => source,
    next: () => wait(30, { value: "late", done: false }),
    return: answersEnd,
  };
  const stream = Readable.from(source);
  stream.on("error", () => {});
  const answers = [reads(iterate(stream), 1), reads(iterate(stream), 1)].flat();
  await wait(3);
  stream.destroy(reason);
  await show(`two iterators, destroy(${reason ?? ""})`, answers, stream);
}

// The source answers the second read and never the first one.
{
  let asked = 0;
  const source: any = {
    [Symbol.asyncIterator]: () => source,
    next: () => asked++ === 0 ? new Promise(() => {}) : Promise.resolve({ value: "b", done: false }),
    return: answersEnd,
  };
  const stream = Readable.from(source);
  const iterator = iterate(stream);
  const first = iterator.next();
  iterator.next().catch(() => {});
  await wait(3);
  stream.destroy();
  await show("the first of two reads", [first], stream);
}

// The source is asked for one chunk at a time, also when several reads wait.
for (const [name, delays, act] of [
  ["slow before fast", [14, 1, 1], "none"],
  ["return() between", [14, 1, 1], "return"],
  ["fails after destroy()", [1, 20], "destroy"],
] as [string, number[], string][]) {
  let asked = 0, running = 0, most = 0;
  const source: any = {
    [Symbol.asyncIterator]: () => source,
    async next() {
      const turn = asked++;
      most = Math.max(most, ++running);
      await wait(delays[turn] ?? 1);
      running--;
      if (act === "destroy" && turn === 1) throw new Error("late");
      return turn < 2 ? { value: "ab"[turn], done: false } : { value: undefined, done: true };
    },
    return: answersEnd,
  };
  const stream = Readable.from(source);
  stream.on("error", () => {});
  const iterator = iterate(stream);
  const answers = reads(iterator, 2);
  if (act === "return") answers.push(iterator.return());
  answers.push(...reads(iterator, 2));
  await wait(6);
  if (act === "destroy") stream.destroy();
  await show(name, answers, stream);
  console.log("asked at once", most);
}

// What a source gave without a promise comes before a destroy() behind the read,
// and so does the end of a stream that has no chunk left.
const ready: [string, () => Readable][] = [
  ["empty array", () => Readable.from([])],
  ["empty set", () => Readable.from(new Set())],
  ["sync generator", () => Readable.from((function* () { yield "a"; })())],
  ["pushed null", () => {
    const stream = new Readable({ read() {} });
    stream.push(null);
    return stream;
  }],
];
for (const [name, make] of ready) {
  for (const plan of ["next destroy", "next return destroy", "next destroy return", "next next destroy", "destroy next"]) {
    const stream = make();
    stream.on("error", () => {});
    const iterator = iterate(stream);
    const answers: Promise<any>[] = [];
    for (const step of plan.split(" ")) {
      if (step === "destroy") stream.destroy();
      else answers.push(iterator[step]());
    }
    await show(`${name}: ${plan}`, answers, stream);
  }
}

// A source that fails in the tick of destroy(), and one that fails later.
for (const delay of [0, 15]) {
  for (const reason of [undefined, new Error("cut")]) {
    const stream = Readable.from((async function* () {
      yield "a";
      if (delay) await wait(delay);
      throw new Error("fail");
    })());
    stream.on("error", () => {});
    const iterator = iterate(stream);
    const answers = [iterator.next()];
    await wait(4);
    answers.push(iterator.next());
    stream.destroy(reason);
    await show(`fails after ${delay} ms, destroy(${reason ?? ""})`, answers, stream);
  }
}
