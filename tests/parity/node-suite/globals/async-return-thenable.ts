// An async function that returns a thenable settles as the thenable's own job
// does, also when the function was suspended before: no wrapper promise adds a
// tick, and `then` does not run before that job.
const turn = () => new Promise<void>((done) => setTimeout(done));
const log: string[] = [];
const ticks = (count: number) => {
  let next = Promise.resolve();
  for (let i = 1; i <= count; i++) next = next.then(() => void log.push(`t${i}`));
};
const show = async (name: string) => {
  await turn();
  console.log(`${name}: ${log.splice(0).join(" ")}`);
};
// Settles at once, or when `finish` is called.
const ready = { then: (ok: (value: string) => void) => (log.push("then"), ok("value")) };
let finish = (_value: string) => {};
const waiting = { then: (ok: (value: string) => void) => void (finish = ok) };

const returned: Record<string, (thenable: any) => Promise<any>> = {
  "at once": async (thenable) => thenable,
  suspended: async (thenable) => {
    await turn();
    return thenable;
  },
  "in try": async (thenable) => {
    try {
      await turn();
      return thenable;
    } finally {
      log.push("finally");
    }
  },
  awaited: async (thenable) => {
    await turn();
    return await thenable;
  },
  "through another": async (thenable) => {
    await turn();
    return returned.suspended(thenable);
  },
};
for (const [name, make] of Object.entries(returned)) {
  const early = {
    get then() {
      log.push("get");
      ticks(5);
      return ready.then;
    },
  };
  make(early).then((value) => log.push(value));
  await turn();
  await turn();
  await show(`${name}, ready`);

  make(waiting).then((value) => log.push(value));
  for (let i = 0; i < 4; i++) await turn();
  ticks(5);
  finish("value");
  await show(`${name}, later`);
}

const failing: Record<string, any> = {
  "getter throws": {
    get then() {
      throw new Error("getter");
    },
  },
  "then throws": {
    then() {
      throw new Error("then");
    },
  },
  "then rejects": { then: (_ok: unknown, no: (error: Error) => void) => no(new Error("no")) },
  "not callable": { then: 1 },
  "settles twice": { then: (ok: (value: unknown) => void) => (ok("first"), ok("second")) },
  "a thenable's thenable": { then: (ok: (value: unknown) => void) => ok(ready) },
};
for (const [name, value] of Object.entries(failing)) {
  await returned.suspended(value).then(
    (result) => log.push(typeof result === "object" ? JSON.stringify(result) : result),
    (error) => log.push(`rejected ${error.message}`),
  );
  await show(name);
}

// Its own promise: the function would wait for itself, so it rejects.
const itself: Record<string, () => Promise<any>> = {
  suspended: async () => {
    await turn();
    return own;
  },
  "in try": async () => {
    try {
      await turn();
      return own;
    } finally {
      log.push("finally");
    }
  },
};
let own: Promise<any>;
for (const [name, make] of Object.entries(itself)) {
  own = make();
  own.then(
    () => log.push("settled"),
    (error) => log.push(`${error.name}: ${error.message}`),
  );
  await turn();
  await show(`${name}, its own promise`);
}

// An array reads `then` as any object does: its own one hides the inherited one.
const proto = Array.prototype as any;
const inherited = function (this: any[], ok: (value: string) => void) {
  ok(`inherited of ${this.length}`);
};
const arrays: Record<string, any> = {
  inherits: [1],
  "own number": Object.assign([1, 2], { then: 1 }),
  "own undefined": Object.assign([1, 2, 3], { then: undefined }),
  "own function": Object.assign([1], { then: (ok: (value: string) => void) => ok("own") }),
  "no prototype": Object.setPrototypeOf([1], null),
};
for (const name of ["at once", "suspended"]) {
  for (const [kind, value] of Object.entries(arrays)) {
    const seen: string[] = [];
    proto.then = inherited;
    returned[name](value).then((result) => {
      seen.push(result === value ? "itself" : String(result));
    });
    await turn();
    await turn();
    delete proto.then;
    console.log(`${name}, ${kind}: ${seen}`);
  }
}
