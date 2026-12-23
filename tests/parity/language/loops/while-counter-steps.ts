// What is known about a counter in front of a loop (a whole number, inside the
// array) must not be used inside the loop when the loop changes the counter in
// another way: a fractional or negative step, a step in a closure, in
// `finally`, in front of `continue`, or through a second variable.

function show(label: string, value: string): void {
  console.log(label + ": " + value);
}

function fractionalReads(): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6]);
  const b = [1, 2, 3, 4, 5, 6];
  const c = Buffer.from([1, 2, 3, 4, 5, 6]);
  let t = "";
  let i = 1;
  while (i <= 4) {
    t += a[i] + "," + b[i] + "," + c[i] + ";";
    i += 0.5;
  }
  return t;
}
function fractionalStores(): string {
  const a = new Float64Array(6);
  const b = [0, 0, 0, 0, 0, 0];
  const c = Buffer.alloc(6);
  const d = new Uint32Array(6);
  let i = 1;
  while (i <= 4) {
    a[i] = i * 2;
    b[i] = i * 2;
    c[i] = i * 2;
    d[i] += i * 2;
    i += 0.5;
  }
  return [a.join(), b.join(), (b as any)[1.5], c.join(), d.join()].join(" ");
}
function parameter(a: Uint8Array, b: number[]): string {
  let i = 0;
  while (i < 3) {
    a[i] = i + 1;
    b[i] = i + 1;
    i += 0.75;
  }
  return a.join() + " " + b.join();
}
function constantStep(step: number): string {
  const a = [1, 2, 3, 4, 5, 6];
  const half = 0.5;
  let t = "";
  let i = 0;
  while (i <= 3) {
    t += a[i] + ",";
    i += half;
  }
  i = 0;
  while (i <= 3) {
    t += a[i] + ",";
    i += step;
  }
  return t;
}
function down(): string {
  const a = Buffer.alloc(16, 7);
  let t = "";
  let i = 5;
  let n = 0;
  while (i <= 10) {
    t += a[i] + ",";
    i -= 3;
    if (++n > 4) break;
  }
  i = 3;
  n = 0;
  while (i <= 6) {
    t += a[i--] + "," + a[--i] + ";";
    if (++n > 3) break;
  }
  i = 5;
  n = 0;
  while (i <= 10) {
    a[i] = n + 20;
    i -= 3;
    if (++n > 4) break;
  }
  return t + a.join();
}
function guarded(): string {
  const a = Buffer.alloc(8, 7);
  const b = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
  let t = "";
  for (const step of [7, -3, 0.5, 1000003]) {
    let i = 1;
    let n = 0;
    if (i >= 0 && i < a.length) {
      while (n < 5) {
        t += a[i] + ",";
        i += step;
        if (++n > 6) break;
      }
    }
    i = 1;
    n = 0;
    if (i >= 0 && i < b.length) {
      do {
        t += b[i] + ",";
        b[i] = n;
        i += step;
        n++;
      } while (n < 5);
    }
    t += ";";
  }
  return t + b.join();
}
function guardedConstantStep(): string {
  const a = Buffer.alloc(8, 7);
  const b = new Uint8Array(8);
  let t = "";
  let i = 1;
  let n = 0;
  if (i >= 0 && i < a.length) {
    while (n < 7) {
      t += a[i] + ",";
      i += 7;
      if (++n > 6) break;
    }
  }
  i = 1;
  n = 0;
  if (i >= 0 && i < b.length) {
    while (n < 7) {
      t += b[i] + ",";
      i--;
      if (++n > 6) break;
    }
  }
  return t;
}
function continued(): string {
  const a = [1, 2, 3, 4, 5, 6, 7, 8];
  let t = "";
  let i = 0;
  let n = 0;
  while (i < 7) {
    t += a[i] + ",";
    if (n++ === 1) {
      i += 0.5;
      continue;
    }
    i++;
  }
  return t;
}
function inFinally(): string {
  const a = new Uint32Array([1, 2, 3, 4, 5, 6, 7, 8]);
  let t = "";
  let i = 1;
  let n = 0;
  while (i <= 6) {
    try {
      t += a[i] + ",";
      if (n === 1) continue;
      i++;
    } finally {
      i += 0.25;
      n++;
    }
  }
  return t;
}
function inClosure(): string {
  const a = [1, 2, 3, 4, 5, 6, 7, 8];
  let t = "";
  let i = 1;
  const step = () => {
    i += 0.5;
  };
  while (i <= 5) {
    step();
    t += a[i] + ",";
  }
  let j = 1;
  let n = 0;
  while (j <= 5) {
    [0].forEach(() => {
      j -= 1.5;
    });
    t += a[j] + ",";
    if (++n > 2) break;
  }
  return t;
}
function secondVariable(): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]);
  let t = "";
  let i = 1;
  let k = 2;
  while (k <= 5) {
    t += a[k] + ",";
    k = i;
    i += 1.5;
  }
  let step = 1;
  i = 0;
  while (i <= 6) {
    t += a[i] + ",";
    i += step;
    step = 0.5;
  }
  return t;
}
function nested(): string {
  const a = [1, 2, 3, 4, 5, 6, 7, 8];
  let t = "";
  let i = 0;
  while (i < 7) {
    let j = 0;
    while (j < 3) {
      t += a[i] + ",";
      i += 0.75;
      j++;
    }
    i++;
  }
  for (let m = 0; m < 2; m++) {
    i = 2;
    while (i <= 6) {
      t += a[i] + ",";
      i += m === 0 ? 1 : 1.5;
    }
  }
  return t;
}
// Counters that stay whole and non-negative, with steps other than `++`.
function whole(): string {
  const a = new Uint32Array(32).map((_, i) => i * 3);
  let t = 0;
  let i = 0;
  while (i < 32) {
    t += a[i];
    i += 3;
  }
  i = 1;
  while (i < 32) {
    t += a[i];
    i = 2 * i + 1;
  }
  i = 31;
  while (i >= 0) {
    t += a[i];
    i -= 5;
  }
  for (let k = 31; k >= 0; k--) t += a[k];
  let lo = 0;
  let hi = 32;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (a[mid] < 50) lo = mid + 1;
    else hi = mid;
  }
  return t + "," + lo + "," + a[lo];
}

// A constant copy keeps the value it was made with.
function copied(): string {
  const a = new Float64Array([1, 2, 3, 4, 5]);
  const b = [1, 2, 3, 4, 5];
  let t = "";
  let i = 0;
  while (i <= 100) {
    const k = i;
    const m = i + 1;
    if (i === 60) {
      i = 0;
      while (i <= 4) {
        t += a[k] + "," + b[k] + "," + a[m] + "," + a[i] + ";";
        a[k] = 9;
        b[i] = 7;
        break;
      }
      i = 99;
    }
    i++;
  }
  return t + a.join() + " " + b.join();
}
// Only one way through makes the counter whole or non-negative.
function oneBranch(c: boolean): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6]);
  const b = [1, 2, 3, 4, 5, 6];
  let t = "";
  let i = 0.5;
  if (c) i = 1;
  while (i <= 4) {
    t += a[i] + "," + b[i] + ";";
    a[i] = 0;
    i++;
  }
  i = -3;
  if (!c) {
    i = -2.5;
  } else {
    i = 2;
  }
  while (i <= 4) {
    t += a[i] + "," + b[i] + ";";
    b[i] = 0;
    i++;
  }
  i = 0.5;
  c && (i = 1);
  while (i <= 4) {
    t += a[i] + ";";
    i++;
  }
  i = 0.5;
  switch (c ? 1 : 2) {
    case 1:
      i = 1;
  }
  while (i <= 4) {
    t += b[i] + ";";
    i++;
  }
  i = 0.5;
  try {
    if (!c) throw new Error("no");
    i = 1;
  } catch {
    t += "caught;";
  }
  while (i <= 4) {
    t += a[i] + ";";
    i++;
  }
  return t + a.join() + " " + b.join();
}
// A counted loop inside: the outer counter as index, bound and start.
function regions(a: Float64Array | number[], step: number): string {
  let t = "";
  let s = 0;
  let i = 0;
  while (i <= 3) {
    for (let j = 0; j < 4; j++) s += a[i + j];
    for (let j = 0; j < i; j++) s += a[j];
    t += s + ",";
    s = 0;
    i += 0.5;
  }
  i = 0;
  while (i < 1) {
    for (let j = i; j < 4; j++) s += a[j];
    t += s + ",";
    s = 0;
    i += step;
  }
  i = 0;
  while (i <= 3) {
    for (let j = 0; j < 4; j++) a[i + j] = j + i;
    i += 0.5;
  }
  i = 0;
  while (i < 1) {
    for (let j = i; j < 6; j++) a[j] = j * 2;
    i += 0.5;
  }
  return t + a.join();
}
function regionsLocal(): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]);
  const b = [1, 2, 3, 4, 5, 6, 7, 8];
  let t = "";
  let s = 0;
  let i = 0;
  while (i <= 3) {
    for (let j = 0; j < 4; j++) s += a[i + j];
    for (let j = 0; j < 4; j++) s += b[i + j];
    t += s + ",";
    s = 0;
    i += 0.5;
  }
  i = 0;
  while (i <= 3) {
    for (let j = 0; j < 4; j++) a[i + j] = j + 10;
    for (let j = 0; j < 4; j++) b[i + j] = j + 10;
    i += 0.5;
  }
  return t + a.join() + " " + b.join();
}
function pushed(step: number): string {
  const m = [1, 2, 3, 4];
  const o: (number | undefined)[] = [];
  let i = 1;
  while (i <= 3) {
    o.push(m[i]);
    i += 0.5;
  }
  i = 1;
  while (i <= 3) {
    o.push(m[i]);
    i += step;
  }
  i = 1;
  do {
    o.push(m[i]);
    i += 0.5;
  } while (i <= 3);
  i = 1;
  for (;;) {
    if (i > 3) break;
    o.push(m[i]);
    i += 0.5;
  }
  const at = { i: 1 };
  while (at.i <= 3) {
    o.push(m[at.i]);
    at.i += 0.5;
  }
  return o.join("|");
}
function plainIf(i: number): string {
  const a = new Float64Array([1, 2, 3, 4, 5]);
  const b = [1, 2, 3, 4, 5];
  let t = "";
  if (i >= 0 && i < a.length) t += a[i] + "," + b[i];
  if (i >= 0 && i <= 4) a[i] = 9;
  return t + ";" + a.join();
}
const top = [1, 2, 3, 4];
const topView = new Float64Array([1, 2, 3, 4, 5, 6]);
const topOut: (number | undefined)[] = [];
const topStep = Number(process.argv[3] ?? 0.5);
let at = 1;
while (at <= 3) {
  topOut.push(top[at]);
  at += 0.5;
}
at = 1;
while (at <= 3) {
  topOut.push(topView[at]);
  topView[at] = at * 10;
  at += topStep;
}

// A statement list that is left in the middle.
function boom(yes: boolean): void {
  if (yes) throw new Error("no");
}
function leftEarly(c: boolean): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6]);
  const b = [1, 2, 3, 4, 5, 6];
  const d = new Uint8Array([1, 2, 3, 4, 5, 6]);
  const e = Buffer.from([1, 2, 3, 4, 5, 6]);
  let t = "";
  let i = 1;
  try {
    i = 0.5;
    boom(c);
    i = 1;
  } catch {}
  while (i <= 4) {
    t += a[i] + "," + b[i] + "," + d[i] + "," + e[i] + ";";
    i++;
  }
  i = 1;
  switch (t.length > 0 ? 0 : 1) {
    case 0:
      i = -2.5;
      if (c) break;
      i = 1;
  }
  while (i <= 4) {
    t += a[i] + "," + b[i] + "," + d[i] + "," + e[i] + ";";
    a[i] = 0;
    b[i] = 0;
    i++;
  }
  i = 1;
  block: {
    i = -2;
    if (c) break block;
    i = 1;
  }
  while (i < d.length) {
    t += a[i] + "," + b[i] + "," + d[i] + "," + e[i] + ";";
    d[i] = 0;
    e[i] = 0;
    i++;
  }
  i = 1;
  try {
    boom(true);
  } catch {
    try {
      i = 0.5;
      boom(c);
      i = 1;
    } catch {}
  }
  while (i <= 4) {
    t += b[i] + "," + d[i] + ";";
    i++;
  }
  return t + a.join() + " " + b.join() + " " + d.join() + " " + e.join();
}
// The test keeps the counter at or above 0, but only where it stands.
function testedCounter(): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6]);
  const b = [1, 2, 3, 4, 5, 6];
  const d = Buffer.from([1, 2, 3, 4, 5, 6]);
  let t = "";
  let i = 1;
  let j = 0;
  let n = 0;
  while (i >= 0 && j < 4) {
    t += a[j] + "," + b[j] + "," + d[j] + ";";
    a[j] = n;
    b[j] = n;
    i--;
    j = i;
    if (i < 0) i = 2;
    if (++n > 6) break;
  }
  i = 1;
  j = 0;
  n = 0;
  while (i >= 0 && j < 4) {
    t += a[j] + "," + b[j] + "," + d[j] + ";";
    d[j] = n;
    i--;
    const k = i;
    j = k;
    if (i < 0) i = 2;
    if (++n > 6) break;
  }
  i = 3;
  while (i >= 0 && b[--i] !== 99) t += a[i] + "," + d[i] + ";";
  i = 3;
  do {
    t += a[i] + "," + b[i] + "," + d[i] + ";";
  } while (i >= 0 && b[--i] !== 99);
  return t + a.join() + " " + b.join() + " " + d.join() + (b as any)[-1];
}
// A module variable that a function changes between the test and the access.
let shared = 1;
function moveShared(by: number): void {
  shared += by;
}
function moduleCounter(by: number): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6]);
  const b = [1, 2, 3, 4, 5, 6];
  const d = Buffer.from([1, 2, 3, 4, 5, 6]);
  let t = "";
  let n = 0;
  shared = 1;
  while (shared <= 4) {
    moveShared(by);
    t += a[shared] + "," + b[shared] + "," + d[shared] + ";";
    b[shared] = n;
    if (++n > 5) break;
  }
  shared = 1;
  if (shared >= 0 && shared < d.length) {
    moveShared(by);
    t += a[shared] + "," + b[shared] + "," + d[shared] + ";";
  }
  return t + b.join();
}
shared = 1;
let sharedOut = "";
while (shared <= 3) {
  sharedOut += topView[shared] + "," + top[shared] + ";";
  moveShared(0.5);
}

// Left at the test, below 0. A length and a copy that the loop changes.
function carried(): string {
  const a = new Float64Array([1, 2, 3, 4, 5, 6]);
  const b = [1, 2, 3, 4, 5, 6];
  const d = Buffer.from([1, 2, 3, 4, 5, 6]);
  let t = "";
  let i = 3;
  let n = 0;
  while (i >= 0) {
    if (n++ !== 2) {
      i--;
      continue;
    }
    i = 2;
  }
  t += i + ":" + a[i] + "," + b[i] + "," + d[i] + ";";
  while (i <= 4) {
    t += a[i] + "," + b[i] + "," + d[i] + ";";
    d[i] = 9;
    i++;
  }
  let min = Math.min(a.length, d.length);
  for (let q = 0; q < 2; q++) {
    for (let j = 0; j < min; j++) t += a[j] + "," + d[j] + ";";
    min = 8;
  }
  let len = 5;
  const e = new Uint8Array(len);
  for (let q = 0; q < 2; q++) {
    for (let j = 0; j < len; j++) {
      t += e[j] + ";";
      e[j] = q + 1;
    }
    len = 7;
  }
  i = 1;
  const k = i;
  n = 0;
  while (n < 3) {
    t += a[k] + "," + a[i] + ";";
    i += 2;
    n++;
  }
  return t + d.join() + " " + e.join();
}

show("fractional reads", fractionalReads());
show("fractional stores", fractionalStores());
show("parameters", parameter(new Uint8Array(4), [0, 0, 0, 0]));
show("constant step", constantStep(0.25));
show("down", down());
show("guarded", guarded());
show("guarded, constant step", guardedConstantStep());
show("continue", continued());
show("finally", inFinally());
show("closure", inClosure());
show("second variable", secondVariable());
show("nested", nested());
show("whole", whole());
show("copied", copied());
show("one branch", oneBranch(true));
show("one branch, not taken", oneBranch(false));
show("regions", regions(new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]), 0.5));
show("regions, number[]", regions([1, 2, 3, 4, 5, 6, 7, 8], 0.25));
show("regions, local", regionsLocal());
show("pushed", pushed(0.5));
show("plain if", [1.5, 2, -1, 0.5, 4, 1e9, NaN].map(plainIf).join(" "));
show("top level", topOut.join("|") + " " + topView.join());
show("left early", leftEarly(true));
show("not left early", leftEarly(false));
show("tested counter", testedCounter());
show("module counter", moduleCounter(0.5) + " " + moduleCounter(-1) + " " + moduleCounter(40));
show("module counter, top level", sharedOut);
show("carried", carried());
