// A destructuring store to a `const` that is still uninitialized throws the
// dead zone's ReferenceError before the const TypeError, as `c = v` does;
// once initialized, the same stores throw the TypeError.

function report(label: string, run: () => void): void {
  try {
    run();
    console.log(label, "no throw");
  } catch (e: any) {
    console.log(label, "threw", e.name + ": " + e.message);
  }
}

// @ts-ignore
const c: number = (stores("before init"), 0);

function stores(when: string): void {
  // @ts-ignore
  report(when + " array:", () => { [c] = [1]; });
  // @ts-ignore
  report(when + " shorthand:", () => { ({ c } = { c: 1 }); });
  // @ts-ignore
  report(when + " key:", () => { ({ k: c } = { k: 1 }); });
  // @ts-ignore
  report(when + " for-of:", () => { for ([c] of [[1]]) {} });
  // @ts-ignore
  report(when + " value used:", () => console.log(([c] = [1])));
  // @ts-ignore
  report(when + " plain:", () => { c = 9; });
}

stores("after init");
console.log("c:", c);
