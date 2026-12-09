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

// [[FallbackSymbol]] is a non-writable, non-enumerable, non-configurable
// data property holding the fresh NumberFormat.
const fallback = Object.getOwnPropertyDescriptor(f, Object.getOwnPropertySymbols(f)[0])!;
console.log(
  "nf-fallback-desc:",
  fallback.writable,
  fallback.enumerable,
  fallback.configurable,
  fallback.value instanceof Intl.NumberFormat,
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

// A Proxy whose getPrototypeOf trap answers the constructor's prototype is
// on the chain, so [[FallbackSymbol]] is defined through its defineProperty trap.
const definedKeys: string[] = [];
const onChain = new Proxy(
  {},
  {
    getPrototypeOf() {
      return Intl.NumberFormat.prototype;
    },
    defineProperty(target, key, desc) {
      definedKeys.push(typeof key);
      Object.defineProperty(target, key, desc);
      return true;
    },
  },
);
const onChainRes = (Intl.NumberFormat as any).call(onChain, "de-DE");
console.log("nf-proxy-chain:", onChainRes === onChain, definedKeys.join(","));

// A Proxy receiver's getPrototypeOf trap runs during the chain check. When it
// allocates enough to move the fresh instance and then answers null, the
// result is that instance, read back from its root after the trap.
let trapGarbage: any[] = [];
let broken = 0;
const trapResults: any[] = [];
for (let round = 0; round < 50; round++) {
  const trapProxy = new Proxy(
    {},
    {
      getPrototypeOf() {
        for (let i = 0; i < 20000; i++) trapGarbage.push({ i, s: "x" + i });
        trapGarbage = [];
        return null;
      },
    },
  );
  const r = (Intl.NumberFormat as any).call(trapProxy, "en-US");
  trapResults.push(r);
  if (r === trapProxy || !(r instanceof Intl.NumberFormat) || r.format(1234.5) !== "1,234.5") {
    broken++;
  }
}
console.log(
  "nf-proxy-trap:",
  trapResults.length,
  broken,
  trapResults.every((r) => r.resolvedOptions().locale === "en-US"),
);
