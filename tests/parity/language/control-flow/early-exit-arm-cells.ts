// Rule EXIT-ARM for cells: after `if (c) A else B` with one arm that always
// leaves, the arm that completes has run. A cell the test narrows (a module
// binding, rule R-SUM-GUARD; a captured local, rule R-CELL-GUARD) holds what
// that arm wrote, directly or through code it called.

// A module binding the completing arm writes.
let next = 0;
function cell(n: number): string {
  if (next > 100) { return "x"; } else { next = 3000000000 + n; }
  const k = next + 1;
  return k + "/" + (k & 7);
}

// Its own update only (every step of the arm reads only the cell).
let upd = 0;
function cellUpdate(): string {
  if (upd > 100) { return "x"; } else { upd += 3000000000; }
  const k = upd + 1;
  return k + "/" + (k & 7);
}

// A constant write.
let cst = 0;
function cellConst(): string {
  if (cst >= 10) { return "x"; } else { cst = 4000000000; }
  const k = cst + 2;
  return k + "/" + (k & 7);
}

// A call in the arm writes the binding; the arm itself does not.
let viaCall = 0;
function bumpCell(): void { viaCall += 3000000000; }
function cellCall(): string {
  if (viaCall > 100) { return "x"; } else { bumpCell(); }
  const k = viaCall + 1;
  return k + "/" + (k & 7);
}

// A getter read in the arm writes the binding.
let viaGet = 0;
const holder = { get v(): number { viaGet = 5000000000; return 1; } };
function cellGetter(): string {
  let q = 0;
  if (viaGet < 10) { q = holder.v; } else { return "x"; }
  const k = viaGet + q;
  return k + "/" + (k & 7);
}

// The arm keeps the binding (narrowing stays).
let kept = 0;
function cellKept(q: number): string {
  if (kept >= 10) { return "x"; } else { q = 5; }
  const k = kept + q;
  return k + "/" + (k & 7);
}

// Locals, for comparison.
function loc(n: number): string {
  let x = n & 15;
  if (x >= 10) { return "x"; } else { x = 3000000000 + n; }
  const y = x + 1;
  return y + "/" + (y & 7);
}
function loc2(n: number): string {
  let x = n & 15;
  if (x < 10) { x = 9007199254740000 + n; } else { return "x"; }
  const y = x + 1;
  return y + "/" + (y & 7);
}

// A captured local the completing arm writes.
function captured(n: number): string {
  let c = n;
  const bump = () => { c += 1; };
  if (c > 100) { return "x"; } else { c = 3000000000 + n; }
  const k = c + 1;
  bump();
  return k + "/" + (k & 7) + "/" + c;
}

// A captured local a closure the arm calls writes.
function capturedCall(n: number): string {
  let c = n;
  const bump = () => { c += 3000000000; };
  if (c > 100) { return "x"; } else { bump(); }
  const k = c + 1;
  return k + "/" + (k & 7);
}

// R-END-RELAY beside EXIT-ARM: the guard's end takes the arm's writes inside
// a loop (the end is no relay of the start alone).
function relay(n: number): string {
  let g = 1;
  for (let i = 0; i < n; i++) {
    if (g > 1e15) { return "big " + i; } else { g = g * 3 + 1; }
    if (g > 2147483647 && (g & 1) === 0) { g = g + 1; }
  }
  return g + "/" + (g & 7);
}
let rv = 1;
function relayCell(n: number): string {
  for (let i = 0; i < n; i++) {
    if (rv > 1e15) { return "big " + i; } else { rv += rv * 2 + 1; }
  }
  return rv + "/" + (rv & 7);
}

const o: string[] = [];
for (let i = 0; i < 3; i++) {
  next = i; upd = i; cst = i; viaCall = i; viaGet = i; kept = i; rv = 1;
  o.push(cell(i), cellUpdate(), cellConst(), cellCall(), cellGetter(), cellKept(i));
  o.push(loc(i), loc2(i), captured(i), capturedCall(i));
  o.push(relay(10 + i * 10), relayCell(10 + i * 10));
}
for (const s of o) console.log(s);
