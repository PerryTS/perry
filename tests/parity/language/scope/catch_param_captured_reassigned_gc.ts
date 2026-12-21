// A catch parameter that a closure captures and that is reassigned, with
// enough allocation to collect between the entry into the catch, the
// reassignment and the reads. Every closure keeps its own entry's binding.

let sink = 0;
function churn(n: number): void {
  let keep: any[] = [];
  for (let i = 0; i < n; i++) {
    keep.push({ i, s: "s" + i, a: [i, i + 1] });
    if (keep.length > 500) {
      sink += keep.length;
      keep = [];
    }
  }
  sink += keep.length;
}

// The catch inside a loop: one binding per entry.
function loopEntries(n: number): any[] {
  const reads: Array<() => any> = [];
  const writes: Array<(v: any) => void> = [];
  for (let k = 0; k < n; k++) {
    try {
      throw { k, tag: "thrown" + k };
    } catch (e: any) {
      reads.push(() => e);
      writes.push((v: any) => {
        e = v;
      });
      churn(3000);
      e = { k: e.k * 10, was: e.tag, list: [k, "v" + k] };
      churn(3000);
    }
  }
  churn(20000);
  const first = reads.map((r) => JSON.stringify(r()));
  for (let k = 0; k < n; k += 2) writes[k](["late", k]);
  churn(20000);
  return [first, reads.map((r) => r())];
}

// Not reassigned on every path, and left by continue and break.
function loopPaths(n: number): any[] {
  const reads: Array<() => any> = [];
  for (let k = 0; k < n; k++) {
    try {
      throw ["t" + k];
    } catch (e: any) {
      reads.push(() => e);
      churn(1000);
      if (k % 3 === 0) continue;
      e = [e[0], "r" + k];
      churn(1000);
      if (k === n - 2) break;
    }
  }
  churn(20000);
  return reads.map((r) => r());
}

// Nested catches, both captured and reassigned, the inner throwing into the
// outer.
function nestedThrow(n: number): any {
  let innerRead: () => any = () => null;
  let outerRead: () => any = () => null;
  try {
    try {
      throw { from: "body", n };
    } catch (inner: any) {
      innerRead = () => inner;
      churn(5000);
      inner = { from: "inner", prev: inner.from };
      churn(5000);
      throw { carried: innerRead(), n: n + 1 };
    }
  } catch (outer: any) {
    outerRead = () => outer;
    churn(5000);
    outer = { from: "outer", got: outer.carried, n: outer.n };
    churn(5000);
  }
  churn(20000);
  return [innerRead(), outerRead()];
}

// The inner catch runs inside the outer catch and throws its reassigned
// parameter to a third one.
function nestedInCatch(n: number): any {
  const reads: Array<() => any> = [];
  try {
    try {
      throw ["a", n];
    } catch (outer: any) {
      reads.push(() => outer);
      try {
        churn(3000);
        throw ["b", outer];
      } catch (inner: any) {
        reads.push(() => inner);
        churn(3000);
        outer = { outer: inner[0] };
        inner = { inner: outer };
        churn(3000);
        throw inner;
      }
    }
  } catch (last: any) {
    reads.push(() => last);
    churn(3000);
    last = [last, "last"];
  }
  churn(20000);
  return reads.map((r) => r());
}

// With a finally, and a catch that rethrows the reassigned value.
let finallyRuns = 0;
function rethrow(n: number): any {
  const log: any[] = [];
  let read: () => any = () => null;
  try {
    try {
      throw { n };
    } catch (e: any) {
      read = () => e;
      churn(5000);
      e = { again: e.n + 1, s: "re" + n };
      churn(5000);
      throw e;
    } finally {
      finallyRuns++;
    }
  } catch (e2: any) {
    log.push(e2, e2 === read(), finallyRuns);
  }
  churn(20000);
  log.push(read());
  return log;
}

function returnWithFinally(n: number): any {
  const log: any[] = [];
  const f = (): any => {
    try {
      throw [n];
    } catch (e: any) {
      const g = () => e;
      churn(5000);
      e = { ret: n, prev: e };
      churn(5000);
      return g();
    } finally {
      churn(5000);
      log.push("finally");
    }
  };
  return [f(), log];
}

function* inGenerator(n: number): Generator<any, any, any> {
  let read: () => any = () => null;
  try {
    throw { n };
  } catch (e: any) {
    read = () => e;
    const sent = yield ["before", e.n];
    churn(3000);
    e = { sent, prev: e.n };
    yield ["after", e, read()];
    churn(3000);
  }
  churn(20000);
  return read();
}

async function inAsync(n: number): Promise<any> {
  let read: () => any = () => null;
  let inside: any = null;
  try {
    await null;
    throw { n };
  } catch (e: any) {
    read = () => e;
    churn(3000);
    e = { n: e.n + 100, s: "async" };
    await null;
    churn(3000);
    inside = [e, read()];
    await null;
  }
  churn(20000);
  return [inside, read()];
}

async function* inAsyncGenerator(n: number): AsyncGenerator<any> {
  try {
    throw [n];
  } catch (e: any) {
    const g = () => e;
    await null;
    e = [n, "ag"];
    yield g();
    churn(5000);
    await null;
    yield [e, g()];
  }
}

const show = (name: string, v: any) => console.log(name, JSON.stringify(v));

show("loopEntries", loopEntries(12));
show("loopPaths", loopPaths(9));
show("nestedThrow", nestedThrow(1));
show("nestedInCatch", nestedInCatch(2));
show("rethrow", rethrow(3));
show("returnWithFinally", returnWithFinally(4));

const it = inGenerator(5);
let step = it.next();
let turn = 0;
while (!step.done) {
  show("generator", step.value);
  churn(3000);
  step = it.next("sent" + turn++);
}
show("generator end", step.value);

(async () => {
  show("async", await inAsync(6));
  for await (const v of inAsyncGenerator(7)) show("async generator", v);
  console.log("sink", sink);
})();
