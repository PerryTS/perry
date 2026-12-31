// `externref`s while calls are active: a start function that calls JS, calls
// that JS makes from inside an import, two instances that share a table, and
// a worker with instances of its own. The module is:
// (module
//   (import "env" "hook" (func $hook (param externref)))
//   (import "env" "give" (func $give (result externref)))
//   (import "env" "table" (table $t 4 externref))
//   (global $own (mut externref) (ref.null extern))
//   (func $start (global.set $own (call $give)) (call $hook (global.get $own)))
//   (start $start)
//   (func (export "around") (param externref) (result externref)
//     (call $hook (local.get 0))
//     (local.get 0))
//   (func (export "pass") (param externref) (result externref) (local.get 0))
//   (func (export "own") (result externref) (global.get $own))
//   (func (export "put") (param i32 externref) (table.set $t (local.get 0) (local.get 1)))
//   (func (export "get") (param i32) (result externref) (table.get $t (local.get 0))))
import { Worker, isMainThread, parentPort } from 'node:worker_threads';

const bytes = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 27, 6, 96, 1, 111, 0, 96, 0, 1, 111, 96, 0, 0, 96, 1,
  111, 1, 111, 96, 2, 127, 111, 0, 96, 1, 127, 1, 111, 2, 37, 3, 3, 101, 110, 118, 4, 104, 111, 111,
  107, 0, 0, 3, 101, 110, 118, 4, 103, 105, 118, 101, 0, 1, 3, 101, 110, 118, 5, 116, 97, 98, 108, 101,
  1, 111, 0, 4, 3, 7, 6, 2, 3, 3, 1, 4, 5, 6, 6, 1, 111, 1, 208, 111, 11, 7, 35, 5,
  6, 97, 114, 111, 117, 110, 100, 0, 3, 4, 112, 97, 115, 115, 0, 4, 3, 111, 119, 110, 0, 5, 3, 112,
  117, 116, 0, 6, 3, 103, 101, 116, 0, 7, 8, 1, 2, 10, 47, 6, 10, 0, 16, 1, 36, 0, 35, 0,
  16, 0, 11, 8, 0, 32, 0, 16, 0, 32, 0, 11, 4, 0, 32, 0, 11, 4, 0, 35, 0, 11, 8, 0,
  32, 0, 32, 1, 38, 0, 11, 6, 0, 32, 0, 37, 0, 11,
]);
const module = new WebAssembly.Module(bytes);

function waste(): void {
  for (let i = 0; i < 20000; i++) [i, { tag: `waste${i}` }].length;
  (globalThis as any).gc?.();
}

function run(name: string): string[] {
  const lines: string[] = [];
  const table = new WebAssembly.Table({ element: 'externref', initial: 4 } as any);
  let hook = (value: any) => { lines.push(`start ${value.tag}`); };
  const make = (tag: string) => {
    const env = { table, give: () => ({ tag }), hook: (value: any) => hook(value) };
    return new WebAssembly.Instance(module, { env }).exports as any;
  };
  const one = make(`${name}1`);
  const two = make(`${name}2`);

  // Far more references cross during the outer call than any limit on them,
  // and the outer call still has its own.
  let depth = 0;
  let same = 0;
  hook = (value: any) => {
    if (depth++ < 3) {
      const inner = { tag: `${value.tag}+` };
      if (one.around(inner) === inner) same++;
    }
    for (let i = 0; i < 3000; i++) {
      const passing = { i };
      if (two.pass(passing) === passing) same++;
    }
    waste();
  };
  const outer = { tag: 'outer' };
  lines.push(`${one.around(outer) === outer} ${same}`);

  // Each instance sees what the other stored, also after collections.
  one.put(0, { tag: 'from one' });
  two.put(1, { tag: 'from two' });
  table.set(2, { tag: 'from js' } as any);
  waste();
  for (let i = 0; i < 3000; i++) one.pass({ i });
  waste();
  lines.push([0, 1, 2].map((i) => `${two.get(i).tag}/${one.get(i).tag}`).join(' '));
  lines.push(`${two.get(0) === table.get(0)} ${one.get(3)} ${one.own().tag} ${two.own().tag}`);
  return lines;
}

if (isMainThread) {
  const worker = new Worker(new URL(import.meta.url));
  const here = run('main');
  worker.on('message', (lines) => {
    console.log(here.join('\n'));
    console.log(lines.join('\n'));
    console.log(run('again').join('\n'));
  });
} else {
  parentPort!.postMessage(run('worker'));
}
