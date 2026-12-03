// ECMA-402 ChainNumberFormat / ChainDateTimeFormat on declared subclasses,
// Object.create instances, duplicate calls, non-extensible receivers, and
// unrelated objects (#15983).

class MyFormat extends Intl.NumberFormat {
  same: boolean;
  constructor() {
    super("en-US");
    const result = (Intl.NumberFormat as any).call(this, "de-DE");
    this.same = result === this;
  }
}

const f = new MyFormat();
console.log(
  "nf-subclass:",
  f.same,
  Object.getPrototypeOf(f) === MyFormat.prototype,
  f.format(1234.5),
  f.resolvedOptions().locale,
  Object.getOwnPropertySymbols(f).length,
);

// Calling Intl.NumberFormat.call(f) a second time tries to redefine the
// non-writable, non-configurable [[FallbackSymbol]] property and throws.
try {
  (Intl.NumberFormat as any).call(f, "fr-FR");
  console.log("nf-repeat: no throw");
} catch (e: any) {
  console.log("nf-repeat:", e.name);
}

// Non-extensible subclass instance cannot receive [[FallbackSymbol]].
class MyNonExtFormat extends Intl.NumberFormat {
  constructor() {
    super("en-US");
  }
}
const nfNe = new MyNonExtFormat();
Object.preventExtensions(nfNe);
try {
  (Intl.NumberFormat as any).call(nfNe, "de-DE");
  console.log("nf-nonext: no throw");
} catch (e: any) {
  console.log("nf-nonext:", e.name);
}

// Object.create(MyFormat.prototype) has no [[InitializedNumberFormat]] yet,
// so ChainNumberFormat attaches [[FallbackSymbol]] and methods unwrap it.
const ocNf: any = Object.create(MyFormat.prototype);
const ocNfRes = (Intl.NumberFormat as any).call(ocNf, "de-DE");
console.log(
  "nf-oc:",
  ocNfRes === ocNf,
  ocNfRes.format(1234.5),
  ocNfRes.resolvedOptions().locale,
);

// DateTimeFormat shares ChainDateTimeFormat.
class MyDateTime extends Intl.DateTimeFormat {
  same: boolean;
  constructor() {
    super("en-US", { timeZone: "UTC" });
    const result = (Intl.DateTimeFormat as any).call(this, "de-DE", { timeZone: "UTC" });
    this.same = result === this;
  }
}
const d = new MyDateTime();
console.log(
  "dtf-subclass:",
  d.same,
  Object.getPrototypeOf(d) === MyDateTime.prototype,
  d.resolvedOptions().locale,
);

// An object not on the constructor's prototype chain gets a fresh instance.
const plain = {};
const plainRes = (Intl.NumberFormat as any).call(plain, "de-DE");
console.log("nf-plain:", plainRes === plain, plainRes instanceof Intl.NumberFormat);

// Intl.Collator has no legacy chain step: even on a subclass instance it returns a fresh object.
class MyCollator extends Intl.Collator {
  same: boolean;
  constructor() {
    super("en-US");
    const result = (Intl.Collator as any).call(this, "de-DE");
    this.same = result === this;
  }
}
const col = new MyCollator();
console.log("collator-subclass:", col.same, Object.getPrototypeOf(col) === MyCollator.prototype);
