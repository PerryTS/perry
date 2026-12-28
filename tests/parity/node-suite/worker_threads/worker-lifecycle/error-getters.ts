// What ends a Worker is sent to its parent: every getter on the way runs,
// whatever its key and however deep in the chain of causes.
import { Worker } from 'node:worker_threads';

const names = ['stack', 'message', 'cause', 'code', 'extra', 'errors', 'inner', 'proto', 'keys', 'descriptor', 'returned'];

function run(label: string, make: (workerData: SharedArrayBuffer) => Worker) {
  return new Promise<void>((resolve) => {
    const shared = new SharedArrayBuffer(names.length * 4);
    const worker = make(shared);
    let failed = 'no error';
    worker.on('error', (error: any) => { failed = typeof error; });
    worker.on('exit', (code) => {
      const flags = new Int32Array(shared);
      console.log(label, failed, code, names.filter((_, i) => flags[i] === 1).join(' '));
      resolve();
    });
  });
}

await run('own', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    getter(e, 'stack', 0, 's'); getter(e, 'message', 1, 'mm'); getter(e, 'cause', 2, 'c');
    getter(e, 'code', 3, 'E_X'); getter(e, 'extra', 4, 1); getter(e, 'errors', 5, []);
    throw e;
`, { eval: true, workerData }));
await run('nested', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    const c = new RangeError('c'); const d = new Error('d');
    getter(d, 'extra', 4, 1); getter(d, 'stack', 0, 'ds'); getter(c, 'cause', 2, d); e.cause = c;
    throw e;
`, { eval: true, workerData }));
await run('values', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    e.cause = { get inner() { seen(6); return 1; } };
    e.code = { get extra() { seen(4); return 2; } };
    throw e;
`, { eval: true, workerData }));
await run('inherited', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    class E extends TypeError { get extra() { seen(4); return 1; } }
    throw new E('x');
`, { eval: true, workerData }));
await run('plain', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    throw { get extra() { seen(4); return { get inner() { seen(6); return 1; } }; } };
`, { eval: true, workerData }));
await run('chain', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    Object.setPrototypeOf(e, new Proxy(TypeError.prototype, {
      getPrototypeOf(t) { seen(7); return Reflect.getPrototypeOf(t); },
      ownKeys(t) { seen(8); return Reflect.ownKeys(t); },
      getOwnPropertyDescriptor(t, k) { seen(9); return Reflect.getOwnPropertyDescriptor(t, k); },
    }));
    throw e;
`, { eval: true, workerData }));
await run('returned', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    Object.setPrototypeOf(e, new Proxy(Object.create(TypeError.prototype), {
      ownKeys() { return ['extra']; },
      getOwnPropertyDescriptor() { return { get() { seen(10); return 1; }, configurable: true, enumerable: true }; },
    }));
    throw e;
`, { eval: true, workerData }));
await run('rejection', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    getter(e, 'extra', 4, 1); getter(e, 'cause', 2, 'c');
    Promise.reject(e);
`, { eval: true, workerData }));
await run('timer', (workerData) => new Worker(`
  const { workerData } = require('node:worker_threads');
  const flags = new Int32Array(workerData);
  const seen = (i) => { flags[i] = 1; };
  const getter = (o, k, i, v) => Object.defineProperty(o, k, { get() { seen(i); return v; }, configurable: true });
  const e = new TypeError('m');
    getter(e, 'extra', 4, 1); getter(e, 'cause', 2, 'c');
    setTimeout(() => { throw e; }, 0);
`, { eval: true, workerData }));
