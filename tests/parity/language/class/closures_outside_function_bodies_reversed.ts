// closures_outside_function_bodies.ts with the readers before the classes, the
// members in reverse order and the last place read first.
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
  for (const [place, get] of places.reverse())
    for (const n of names) await run(place + " " + n, get(n));
}

const names = ["asyncLoop", "generatorLoop", "asyncGeneratorLoop", "asyncFinally", "generatorFinally", "asyncGeneratorReturn"];

class Instance {
  asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
  generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
}

class Static {
  static asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
  static generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  static asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  static asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  static generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  static asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
}

class Private {
  #asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
  #generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  #asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  #asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  #generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  #asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  all(): any {
    return { asyncGeneratorReturn: this.#asyncGeneratorReturn, generatorFinally: this.#generatorFinally, asyncFinally: this.#asyncFinally, asyncGeneratorLoop: this.#asyncGeneratorLoop, generatorLoop: this.#generatorLoop, asyncLoop: this.#asyncLoop };
  }
}

class Nested {
  members: any = {
  asyncGeneratorReturn: async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  },
  generatorFinally: function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  },
  asyncFinally: async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  },
  asyncGeneratorLoop: async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  },
  generatorLoop: function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  },
  asyncLoop: async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  },
  };
}

const make = () => class {
  asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
  generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
};

const prefix: string = "get ";
class Computed {
  [prefix + 'asyncGeneratorReturn'](): any { return async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }; }
  [prefix + 'generatorFinally'](): any { return function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  [prefix + 'asyncFinally'](): any { return async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  [prefix + 'asyncGeneratorLoop'](): any { return async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  [prefix + 'generatorLoop'](): any { return function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  [prefix + 'asyncLoop'](): any { return async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
}

class ComputedStaticGetter {
  static get [prefix + 'asyncGeneratorReturn'](): any { return async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }; }
  static get [prefix + 'generatorFinally'](): any { return function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  static get [prefix + 'asyncFinally'](): any { return async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }; }
  static get [prefix + 'asyncGeneratorLoop'](): any { return async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  static get [prefix + 'generatorLoop'](): any { return function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
  static get [prefix + 'asyncLoop'](): any { return async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }; }
}

class Default {
  asyncGeneratorReturn: any = (f: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }) => f;
  generatorFinally: any = (f: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }) => f;
  asyncFinally: any = (f: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }) => f;
  asyncGeneratorLoop: any = (f: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) => f;
  generatorLoop: any = (f: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) => f;
  asyncLoop: any = (f: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) => f;
}

async function run(label: string, f: any) {
  let r = f();
  if (r && typeof r.next === "function") {
    let step = await r.next();
    while (!step.done) step = await r.next();
    r = step.value;
  }
  console.log(label, String(await r));
}

main();
