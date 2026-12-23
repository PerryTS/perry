// A closure in a class field initializer or a computed member is compiled like
// the same closure in a function: a binding written after its capture is shared
// (one per iteration), every `finally` runs on the way out, and `return` in an
// async generator awaits its operand inside the `try`.
async function run(label: string, f: any) {
  let r = f();
  if (r && typeof r.next === "function") {
    let step = await r.next();
    while (!step.done) step = await r.next();
    r = step.value;
  }
  console.log(label, String(await r));
}

const names = ["asyncLoop", "generatorLoop", "asyncGeneratorLoop", "asyncFinally", "generatorFinally", "asyncGeneratorReturn"];

class Instance {
  asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
}

class Static {
  static asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  static generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  static asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  static asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  static generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  static asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
}

class Private {
  #asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  #generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  #asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  #asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  #generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  #asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
  all(): any {
    return { asyncLoop: this.#asyncLoop, generatorLoop: this.#generatorLoop, asyncGeneratorLoop: this.#asyncGeneratorLoop, asyncFinally: this.#asyncFinally, generatorFinally: this.#generatorFinally, asyncGeneratorReturn: this.#asyncGeneratorReturn };
  }
}

class Nested {
  members: any = {
  asyncLoop: async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  },
  generatorLoop: function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  },
  asyncGeneratorLoop: async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  },
  asyncFinally: async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  },
  generatorFinally: function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  },
  asyncGeneratorReturn: async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  },
  };
}

const make = () => class {
  asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
};

const prefix: string = "get ";
class Computed {
  [prefix + 'asyncLoop'](): any { return async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  [prefix + 'generatorLoop'](): any { return function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  [prefix + 'asyncGeneratorLoop'](): any { return async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  [prefix + 'asyncFinally'](): any { return async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  [prefix + 'generatorFinally'](): any { return function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  [prefix + 'asyncGeneratorReturn'](): any { return async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }; }
}

class ComputedStaticGetter {
  static get [prefix + 'asyncLoop'](): any { return async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  static get [prefix + 'generatorLoop'](): any { return function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  static get [prefix + 'asyncGeneratorLoop'](): any { return async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  static get [prefix + 'asyncFinally'](): any { return async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  static get [prefix + 'generatorFinally'](): any { return function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  static get [prefix + 'asyncGeneratorReturn'](): any { return async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }; }
}

class Default {
  asyncLoop: any = (f: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) => f;
  generatorLoop: any = (f: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) => f;
  asyncGeneratorLoop: any = (f: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) => f;
  asyncFinally: any = (f: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }) => f;
  generatorFinally: any = (f: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }) => f;
  asyncGeneratorReturn: any = (f: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }) => f;
}

async function main() {
  const computed: any = new Computed(), getters: any = ComputedStaticGetter, defaults: any = new Default();
  const places: [string, (name: string) => any][] = [
    ["instance", (n) => (new Instance() as any)[n]],
    ["static", (n) => (Static as any)[n]],
    ["private", (n) => new Private().all()[n]],
    ["nested", (n) => new Nested().members[n]],
    ["expression", (n) => (new (make())() as any)[n]],
    ["computed", (n) => computed[prefix + n]()],
    ["computed getter", (n) => getters[prefix + n]],
    ["default", (n) => defaults[n]()],
  ];
  for (const [place, get] of places)
    for (const n of names) await run(place + " " + n, get(n));
}

main();
