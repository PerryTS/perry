// A `for-in` / `for-of` / `for await` head naming an existing `const` throws
// `TypeError: Assignment to constant variable.` before the body runs (#16354).

function report(label: string, run: () => void): void {
  try {
    run();
    console.log(label, "no throw");
  } catch (e: any) {
    console.log(label, "threw", e.name + ": " + e.message);
  }
}

const x: number = 0;
let ranX = false;
try {
  // @ts-ignore
  for (x of [1]) { ranX = true; }
  console.log("module for-of: no throw", ranX, x);
} catch (e: any) {
  console.log("module for-of: threw", e.name + ": " + e.message, "body ran =", ranX);
}

const y: string = "k";
let ranY = false;
try {
  // @ts-ignore
  for (y in { a: 1 }) { ranY = true; }
  console.log("module for-in: no throw", ranY, y);
} catch (e: any) {
  console.log("module for-in: threw", e.name + ": " + e.message, "body ran =", ranY);
}

report("fn for-of:", () => {
  const a = 0;
  // @ts-ignore
  for (a of [1, 2]) { console.log("body ran"); }
});

report("fn for-in:", () => {
  const b = "";
  // @ts-ignore
  for (b in { p: 1 }) { console.log("body ran"); }
});

report("fn for-of empty:", () => {
  const c = 0;
  // @ts-ignore
  for (c of []) { console.log("body ran"); }
});

async function* g() { yield 1; }

async function main(): Promise<void> {
  const z = 0;
  let ranZ = false;
  try {
    // @ts-ignore
    for await (z of g()) { ranZ = true; }
    console.log("for await: no throw", ranZ, z);
  } catch (e: any) {
    console.log("for await: threw", e.name + ": " + e.message, "body ran =", ranZ);
  }
  let w = 0;
  for await (w of g()) { console.log("for await let body:", w); }
  console.log("for await let after:", w);
}

main();

report("plain assignment:", () => {
  const d = 1;
  // @ts-ignore
  d = 2;
});

function* closing() {
  try {
    yield 1;
  } finally {
    console.log("generator closed");
  }
}

report("generator for-of:", () => {
  const e = 0;
  // @ts-ignore
  for (e of closing()) { console.log("body ran"); }
});
