// A closure in any place TypeScript adds or JavaScript has outside a function body is compiled like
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

const seen: any = {};
const see = (place: string, name: string, f: any): any => { (seen[place] ??= {})[name] = f; return 1; };
function decorate(place: string, name: string, f: any): any { see(place, name, f); return () => {}; }
function mixin(name: string, f: any): any { see("heritage", name, f); return class {}; }

namespace Space {
  export class Fields {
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
  export const asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  export const generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  export const asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  };
  export const asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  };
  export const generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  };
  export const asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  };
}

enum Values {
  asyncLoop = see('enum', 'asyncLoop', async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }),
  generatorLoop = see('enum', 'generatorLoop', function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }),
  asyncGeneratorLoop = see('enum', 'asyncGeneratorLoop', async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }),
  asyncFinally = see('enum', 'asyncFinally', async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }),
  generatorFinally = see('enum', 'generatorFinally', function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }),
  asyncGeneratorReturn = see('enum', 'asyncGeneratorReturn', async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }),
}

  @decorate('class decorator', 'asyncLoop', async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  })
  @decorate('class decorator', 'generatorLoop', function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  })
  @decorate('class decorator', 'asyncGeneratorLoop', async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  })
  @decorate('class decorator', 'asyncFinally', async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  })
  @decorate('class decorator', 'generatorFinally', function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  })
  @decorate('class decorator', 'asyncGeneratorReturn', async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  })
class Decorated {
  @decorate('member decorator', 'asyncLoop', async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) m_asyncLoop() {}
  @decorate('member decorator', 'generatorLoop', function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) m_generatorLoop() {}
  @decorate('member decorator', 'asyncGeneratorLoop', async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) m_asyncGeneratorLoop() {}
  @decorate('member decorator', 'asyncFinally', async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }) m_asyncFinally() {}
  @decorate('member decorator', 'generatorFinally', function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }) m_generatorFinally() {}
  @decorate('member decorator', 'asyncGeneratorReturn', async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }) m_asyncGeneratorReturn() {}
}

class Parameter {
  constructor(public asyncLoop: any = async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }, public generatorLoop: any = function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }, public asyncGeneratorLoop: any = async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }, public asyncFinally: any = async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }, public generatorFinally: any = function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }, public asyncGeneratorReturn: any = async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }) {}
}

class Generic<T> {
  constructor(public t: T) {}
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

class Block {
  static {
  see('static block', 'asyncLoop', async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  });
  see('static block', 'generatorLoop', function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  });
  see('static block', 'asyncGeneratorLoop', async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  });
  see('static block', 'asyncFinally', async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  });
  see('static block', 'generatorFinally', function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  });
  see('static block', 'asyncGeneratorReturn', async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  });
  }
  [see('computed key', 'asyncLoop', async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) + 'asyncLoop']() {}
  [see('computed key', 'generatorLoop', function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) + 'generatorLoop']() {}
  [see('computed key', 'asyncGeneratorLoop', async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) + 'asyncGeneratorLoop']() {}
  [see('computed key', 'asyncFinally', async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }) + 'asyncFinally']() {}
  [see('computed key', 'generatorFinally', function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }) + 'generatorFinally']() {}
  [see('computed key', 'asyncGeneratorReturn', async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }) + 'asyncGeneratorReturn']() {}
}

  class Heritage_asyncLoop extends mixin('asyncLoop', async () => {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) {}
  class Heritage_generatorLoop extends mixin('generatorLoop', function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) {}
  class Heritage_asyncGeneratorLoop extends mixin('asyncGeneratorLoop', async function* (): any {
    const fs: any[] = [];
    for (let i = 0; i < 3; i++) { let k: any = i; fs.push(() => k); yield 0; await 0; k = k + 10; }
    return fs.map((f) => f()).join();
  }) {}
  class Heritage_asyncFinally extends mixin('asyncFinally', async () => {
    const log: any[] = [];
    for (let i = 0; i < 2; i++) {
      try { await 0; if (i === 1) return log; } finally { log.push("finally" + i); }
    }
    return log;
  }) {}
  class Heritage_generatorFinally extends mixin('generatorFinally', function* (): any {
    const log: any[] = [];
    for (let i = 0; i < 3; i++) {
      try { yield 0; if (i === 0) continue; break; } finally { log.push("finally" + i); }
    }
    return log;
  }) {}
  class Heritage_asyncGeneratorReturn extends mixin('asyncGeneratorReturn', async function* (): any {
    try { return Promise.reject("operand"); } catch (e) { return "caught " + e; }
  }) {}

async function main() {
  void [Values.asyncLoop, new Decorated(), new Block()];
  const places: any = {
    "namespace class": new Space.Fields(), namespace: Space, parameter: new Parameter(),
    generic: new Generic<number>(1), ...seen,
  };
  for (const place of Object.keys(places))
    for (const n of names) await run(place + " " + n, places[place][n]);
}

main();
