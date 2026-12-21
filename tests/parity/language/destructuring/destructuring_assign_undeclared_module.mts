// In a module every destructuring-assignment target naming an undeclared
// identifier throws ReferenceError when the store runs; an empty for-of head
// never stores (#16805).

export {};

function report(label: string, run: () => void): void {
  try {
    run();
    console.log(label, "no throw");
  } catch (e: any) {
    console.log(label, "threw", e.name + ": " + e.message);
  }
}

// @ts-ignore
report("empty for-of:", () => { for ([m0] of []) {} });
// @ts-ignore
report("for-of:", () => { for ([m1] of [[1]]) {} });
// @ts-ignore
report("array:", () => { [m2] = [2]; });
// @ts-ignore
report("object:", () => { ({ m3 } = { m3: 3 }); });
console.log("globals:", ["m1", "m2", "m3"].filter((n) => n in globalThis));
