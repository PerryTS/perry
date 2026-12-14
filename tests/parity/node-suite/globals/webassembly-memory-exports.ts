// Every export appears under its own name, by its external kind. A memory is
// one WebAssembly.Memory object however many names and instances reach it, and
// its `buffer` is fresh after a grow.
type Section = number[];

const name = (s: string) => [s.length, ...[...s].map((c) => c.charCodeAt(0))];
const section = (id: number, items: number[][]): Section => {
  const body = [items.length, ...items.flat()];
  return [id, body.length, ...body];
};
const FUNC = 0;
const TABLE = 1;
const MEMORY = 2;
const GROW = [0, 0x20, 0, 0x40, 0, 0x0b]; // memory.grow(arg)
const TYPES = [
  [0x60, 1, 0x7f, 1, 0x7f], // (i32) -> i32, the default
  [0x60, 0, 0], // a start function
  [0x60, 1, 0x70, 0], // (funcref) -> ()
];
const CALL_INDIRECT = [0, 0x20, 0, 0x41, 0, 0x11, 0, 0, 0x0b]; // table[0](arg)
const LOAD = [0, 0x20, 0, 0x2d, 0, 0, 0x0b]; // i32.load8_u(arg)
const sized = (body: number[]) => [body.length, ...body];

interface Spec {
  imports?: number[][];
  bodies?: number[][];
  types?: number[]; // of the bodies
  tables?: number[][];
  start?: number;
  elements?: number[][];
  memories?: number[][];
  exports: number[][];
}

function build(spec: Spec): WebAssembly.Module {
  const bodies = spec.bodies ?? [];
  const bytes = [0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, ...section(1, TYPES)];
  if (spec.imports) bytes.push(...section(2, spec.imports));
  if (bodies.length) bytes.push(...section(3, bodies.map((_, i) => [spec.types?.[i] ?? 0])));
  if (spec.tables) bytes.push(...section(4, spec.tables));
  if (spec.memories) bytes.push(...section(5, spec.memories));
  bytes.push(...section(7, spec.exports));
  if (spec.start !== undefined) bytes.push(8, 1, spec.start);
  if (spec.elements) bytes.push(...section(9, spec.elements));
  if (bodies.length) bytes.push(...section(10, bodies.map(sized)));
  return new WebAssembly.Module(new Uint8Array(bytes));
}
const exported = (s: string, kind: number, index: number) => [...name(s), kind, index];
const importMemory = (field: string) => [...name("env"), ...name(field), MEMORY, 0, 1];
const importFunc = (field: string) => [...name("env"), ...name(field), FUNC, 0];
const importTable = (field: string) => [...name("env"), ...name(field), TABLE, 0x70, 0, 1];
const element = (func: number) => [0, 0x41, 0, 0x0b, 1, func]; // table[0] = func
const exportsOf = (m: WebAssembly.Module, imports?: any): any =>
  new WebAssembly.Instance(m, imports).exports;

for (const memory of ["memory", "v"]) {
  const e = exportsOf(build({ memories: [[0, 1]], exports: [exported(memory, MEMORY, 0)] }));
  console.log(memory, Object.keys(e).join(), e[memory] instanceof WebAssembly.Memory, e[memory].buffer.byteLength);
  console.log("absent", typeof e.memory === (memory === "memory" ? "object" : "undefined"));
}

{
  const e = exportsOf(build({ bodies: [GROW], exports: [exported("f", FUNC, 0)] , memories: [[0, 1]] }));
  console.log("not exported", Object.keys(e).join(), e.f(1), e.f(0));
}
{
  const e = exportsOf(build({ bodies: [[0, 0x20, 0, 0x0b]], exports: [exported("id", FUNC, 0)] }));
  console.log("no memory", Object.keys(e).join(), e.id(7), e.memory);
}

{
  const e = exportsOf(build({
    bodies: [GROW, LOAD],
    memories: [[0, 1]],
    exports: [exported("a", MEMORY, 0), exported("g", FUNC, 0), exported("b", MEMORY, 0), exported("l", FUNC, 1)],
  }));
  console.log("two names", e.a === e.b, e.a.buffer === e.b.buffer);
  const before = e.a.buffer;
  const view = new Uint8Array(before);
  view[5] = 65;
  console.log("same buffer without a grow", e.l(5), e.a.buffer === before);
  console.log("grow", e.g(2), before.byteLength, view.length, e.b.buffer.byteLength, e.a.buffer === e.b.buffer);
  new Uint8Array(e.b.buffer)[70000] = 9;
  console.log("after", e.l(5), e.l(70000), new Uint8Array(e.a.buffer)[5]);
  const second = e.a.buffer;
  console.log("js grow", e.b.grow(1), second.byteLength, e.a.buffer.byteLength);
  const third = e.a.buffer;
  console.log("js grow 0", e.a.grow(0), third.byteLength, third === e.a.buffer, e.a.buffer.byteLength);
  console.log("still live", e.l(70000));
}

{
  const memory = new WebAssembly.Memory({ initial: 1 });
  const start = memory.buffer;
  const module = build({
    imports: [importMemory("m")],
    bodies: [GROW, LOAD],
    exports: [exported("out", MEMORY, 0), exported("again", MEMORY, 0), exported("g", FUNC, 0), exported("l", FUNC, 1)],
  });
  const one = exportsOf(module, { env: { m: memory } });
  const two = exportsOf(module, { env: { m: one.out } });
  console.log("re-exported", one.out === memory, one.again === memory, two.out === memory, memory.buffer === start);
  console.log("wasm grow", two.g(1), start.byteLength, memory.buffer.byteLength);
  new Uint8Array(memory.buffer)[65536] = 33;
  console.log("seen by one", one.l(65536), one.out.buffer.byteLength);
  const held = memory.buffer;
  console.log("grow by one", one.g(1), held.byteLength, two.l(65536), two.out.buffer.byteLength);
  console.log("js grow", memory.grow(1), one.l(65536), two.g(0), memory.buffer.byteLength);
}

{
  // An imported memory the module does not export.
  const memory = new WebAssembly.Memory({ initial: 1 });
  const e = exportsOf(
    build({ imports: [importMemory("m")], bodies: [GROW], exports: [exported("g", FUNC, 0)] }),
    { env: { m: memory } },
  );
  const held = memory.buffer;
  console.log("import only", e.g(1), held.byteLength, memory.buffer.byteLength);
}

{
  // The grow happens in wasm, then wasm calls back into JS.
  let e: any;
  let held: ArrayBuffer;
  const peek = (x: number) => {
    const now = e.q.buffer;
    console.log("in import", held.byteLength, now.byteLength, now === held);
    new Uint8Array(now)[70000] = 77;
    return now.byteLength + x;
  };
  e = exportsOf(
    build({
      imports: [importFunc("peek")],
      bodies: [[0, 0x20, 0, 0x40, 0, 0x10, 0, 0x0b], LOAD],
      memories: [[0, 1]],
      exports: [exported("q", MEMORY, 0), exported("run", FUNC, 1), exported("l", FUNC, 2)],
    }),
    { env: { peek } },
  );
  held = e.q.buffer;
  console.log("grow then import", e.run(1), e.l(70000), e.q.buffer.byteLength);
}

{
  // Two memories are two objects, and a memory imported twice is one.
  const e = exportsOf(build({
    memories: [[0, 1], [0, 2]],
    exports: [exported("y", MEMORY, 1), exported("x", MEMORY, 0), exported("z", MEMORY, 1)],
  }));
  console.log("two memories", Object.keys(e).join(), e.x === e.y, e.y === e.z, e.x.buffer.byteLength, e.y.buffer.byteLength);
  const m = new WebAssembly.Memory({ initial: 1 });
  const t = exportsOf(
    build({
      imports: [importMemory("a"), importMemory("b")],
      memories: [[0, 3]],
      exports: [exported("a", MEMORY, 0), exported("b", MEMORY, 1), exported("own", MEMORY, 2)],
    }),
    { env: { a: m, b: m } },
  );
  console.log("imported twice", t.a === m, t.b === m, t.own === m, t.own.buffer.byteLength);
}

WebAssembly.instantiate(build({ memories: [[0, 1]], exports: [exported("v", MEMORY, 0)] })).then((i: any) => {
  console.log("instantiate", Object.keys(i.exports).join(), i.exports.v.buffer.byteLength);
});

// wasm code of one instance runs the code of another, whose memory grows.
const grower = build({
  memories: [[0, 1]],
  bodies: [GROW, LOAD],
  exports: [exported("m", MEMORY, 0), exported("g", FUNC, 0), exported("l", FUNC, 1)],
});
const check = (label: string, owner: any, grow: () => any) => {
  const held = owner.m.buffer;
  const view = new Uint8Array(held);
  view[3] = 44;
  const result = grow();
  console.log(label, result, held.byteLength, view.length, owner.m.buffer.byteLength, owner.m.buffer === held);
  const now = new Uint8Array(owner.m.buffer);
  now[now.length - 1] = 55;
  console.log(label, now[3], owner.l(now.length - 1));
};
const CALL_IMPORT = [0, 0x20, 0, 0x10, 0, 0x0b];

{
  // Through an imported function, also two instances away.
  const a = exportsOf(grower);
  const caller = build({ imports: [importFunc("f")], bodies: [CALL_IMPORT], exports: [exported("run", FUNC, 1)] });
  const b = exportsOf(caller, { env: { f: a.g } });
  const c = exportsOf(caller, { env: { f: b.run } });
  check("function import", a, () => b.run(1));
  check("two away", a, () => c.run(2));
  // Re-exported: the function is the import itself.
  const d = exportsOf(
    build({ imports: [importFunc("f")], exports: [exported("f", FUNC, 0)] }),
    { env: { f: a.g } },
  );
  check("function re-export", a, () => d.f(1));
}
{
  // Through a table JS made, filled by set and by grow.
  const a = exportsOf(grower);
  const b = exportsOf(grower);
  const table = new WebAssembly.Table({ element: "anyfunc", initial: 1 });
  const c = exportsOf(
    build({ imports: [importTable("t")], bodies: [CALL_INDIRECT], exports: [exported("run", FUNC, 0)] }),
    { env: { t: table } },
  );
  table.set(0, a.g);
  check("table set", a, () => c.run(1));
  table.set(0, b.g);
  check("table set again", b, () => c.run(1));
  const other = new WebAssembly.Table({ element: "anyfunc", initial: 0 });
  other.grow(1, a.g);
  const d = exportsOf(
    build({ imports: [importTable("t")], bodies: [CALL_INDIRECT], exports: [exported("run", FUNC, 0)] }),
    { env: { t: other } },
  );
  check("table grow", a, () => d.run(1));
}
{
  // Through the caller's own table, which the owner's element segment fills.
  const a = exportsOf(build({
    tables: [[0x70, 0, 1]],
    bodies: [CALL_INDIRECT],
    exports: [exported("run", FUNC, 0), exported("t", TABLE, 0)],
  }));
  const b = exportsOf(
    build({
      imports: [importTable("t")],
      memories: [[0, 1]],
      bodies: [GROW, LOAD],
      exports: [exported("m", MEMORY, 0), exported("l", FUNC, 1)],
      elements: [element(0)],
    }),
    { env: { t: a.t } },
  );
  check("element segment", b, () => a.run(1));
  check("table get", b, () => a.t.get(0)(1));
}
{
  // Through a function reference passed to an imported function.
  const a = exportsOf(build({
    tables: [[0x70, 0, 1]],
    bodies: [CALL_INDIRECT, [0, 0x41, 0, 0x20, 0, 0x26, 0, 0x0b]],
    types: [0, 2],
    exports: [exported("run", FUNC, 0), exported("keep", FUNC, 1)],
  }));
  const b = exportsOf(
    build({
      imports: [[...name("env"), ...name("keep"), FUNC, 2]],
      memories: [[0, 1]],
      bodies: [GROW, LOAD, [0, 0xd2, 1, 0x10, 0, 0x20, 0, 0x0b]],
      exports: [exported("m", MEMORY, 0), exported("g", FUNC, 1), exported("l", FUNC, 2), exported("give", FUNC, 3)],
    }),
    { env: { keep: a.keep } },
  );
  console.log("give", b.give(5));
  check("function reference", b, () => a.run(1));
}
{
  // The other instance's memory, seen from an import before the call returns.
  const a = exportsOf(grower);
  const held = a.m.buffer;
  const peek = (x: number) => {
    console.log("in import", held.byteLength, a.m.buffer.byteLength);
    return x;
  };
  const b = exportsOf(
    build({
      imports: [importFunc("f"), importFunc("peek")],
      bodies: [[0, 0x20, 0, 0x10, 0, 0x10, 1, 0x0b]],
      exports: [exported("run", FUNC, 2)],
    }),
    { env: { f: a.g, peek } },
  );
  console.log("grow there then import", b.run(1), a.m.buffer.byteLength);
}
{
  // A start function grows an imported memory, and may then trap.
  const START = [0, 0x41, 1, 0x40, 0, 0x1a];
  for (const trap of [false, true]) {
    const memory = new WebAssembly.Memory({ initial: 1 });
    const held = memory.buffer;
    let failed = false;
    try {
      exportsOf(
        build({
          imports: [importMemory("m")],
          bodies: [[...START, ...(trap ? [0] : []), 0x0b]],
          types: [1],
          start: 0,
          exports: [exported("m", MEMORY, 0)],
        }),
        { env: { m: memory } },
      );
    } catch {
      failed = true;
    }
    console.log("start", failed === trap, held.byteLength, memory.buffer.byteLength);
  }
}
