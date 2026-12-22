// A catch parameter that a closure captures and that is reassigned lives in
// one binding: the closure and the catch body see every write, whatever the
// new value is.

function toArray(n: number): number[] {
  try {
    if (n > 0) throw [n];
    return [];
  } catch (e: any) {
    const g = () => e;
    e = [n, 2];
    return [...e, ...g()];
  }
}

function toObject(n: number): any {
  try {
    throw { n };
  } catch (e: any) {
    const g = () => e;
    e = { m: n + 1, prev: e.n };
    return [e, g()];
  }
}

function toString(n: number): any {
  try {
    throw new Error("boom " + n);
  } catch (e: any) {
    const g = () => e;
    const msg = e.message;
    e = msg + " / " + "again".repeat(2);
    return [e, g(), typeof g()];
  }
}

function toClosure(n: number): any {
  try {
    throw n;
  } catch (e: any) {
    const g = () => e;
    e = (x: number) => x * n;
    return [typeof e, e(3), g()(4)];
  }
}

function toNumber(n: number): any {
  try {
    throw [n];
  } catch (e: any) {
    const g = () => e;
    e = n + 100;
    return [e, g()];
  }
}

function numberThenArray(n: number): any {
  try {
    throw n;
  } catch (e: any) {
    const g = () => e;
    const before = g();
    e = [before, n * 2];
    return [before, e, g()];
  }
}

function writeInsideClosure(n: number): any {
  try {
    throw "first";
  } catch (e: any) {
    const set = (v: any) => {
      e = v;
    };
    const get = () => e;
    set([n, n]);
    const a = e;
    set({ k: n });
    return [a, e, get()];
  }
}

function nested(n: number): any {
  try {
    throw [1];
  } catch (outer: any) {
    const go = () => outer;
    try {
      throw [2];
    } catch (inner: any) {
      const gi = () => inner;
      inner = [n, "inner"];
      outer = { outer: gi() };
    }
    return [go(), outer];
  }
}

function closureOutlivesCatch(n: number): () => any {
  let keep: () => any = () => null;
  try {
    throw "x";
  } catch (e: any) {
    keep = () => e;
    e = [n, "kept"];
  }
  return keep;
}

function perEntryBinding(): any[] {
  const fs: Array<() => any> = [];
  for (let i = 0; i < 3; i++) {
    try {
      throw i;
    } catch (e: any) {
      fs.push(() => e);
      e = [i, i * i];
    }
  }
  return fs.map((f) => f());
}

function noBinding(n: number): any {
  let seen: any = null;
  try {
    throw [n];
  } catch {
    const g = () => seen;
    seen = [n, "no-binding"];
    return g();
  }
}

function destructured(n: number): any {
  try {
    throw new Error("m" + n);
  } catch ({ message }: any) {
    const g = () => message;
    message = [message, n];
    return [message, g()];
  }
}

function withFinally(n: number): any {
  const log: any[] = [];
  try {
    throw [n];
  } catch (e: any) {
    const g = () => e;
    e = { fin: n };
    log.push(g());
  } finally {
    log.push("finally");
  }
  return log;
}

function pressure(n: number): any {
  try {
    throw [n];
  } catch (e: any) {
    const g = () => e;
    e = [n, { deep: [n + 1] }];
    let junk: any[] = [];
    for (let i = 0; i < 20000; i++) junk.push({ i, s: "s" + i });
    junk = [];
    return [g(), e, junk.length];
  }
}

async function inAsync(n: number): Promise<any> {
  try {
    await null;
    throw [n];
  } catch (e: any) {
    const g = () => e;
    await null;
    e = [n, "async"];
    await null;
    return [e, g()];
  }
}

console.log(JSON.stringify(toArray(5)));
console.log(JSON.stringify(toObject(5)));
console.log(JSON.stringify(toString(5)));
console.log(JSON.stringify(toClosure(5)));
console.log(JSON.stringify(toNumber(5)));
console.log(JSON.stringify(numberThenArray(5)));
console.log(JSON.stringify(writeInsideClosure(5)));
console.log(JSON.stringify(nested(5)));
console.log(JSON.stringify(closureOutlivesCatch(5)()));
console.log(JSON.stringify(perEntryBinding()));
console.log(JSON.stringify(noBinding(5)));
console.log(JSON.stringify(destructured(5)));
console.log(JSON.stringify(withFinally(5)));
console.log(JSON.stringify(pressure(5)));

let topLevel: any = null;
try {
  throw [7];
} catch (e: any) {
  topLevel = () => e;
  e = [7, "top"];
}
console.log(JSON.stringify(topLevel()));

inAsync(5).then((r) => console.log(JSON.stringify(r)));
