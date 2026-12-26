// An error thrown in a Worker reaches the parent with the values of its
// properties, as in Node.
import { Worker, isMainThread, workerData } from 'node:worker_threads';

const many = () => {
  const list: any[] = [];
  for (let i = 0; i < 3000; i++) list.push({ i, text: 'x' + i });
  return list.length;
};
const kinds: Record<string, () => any> = {
  object: () => ({ z: 1 }),
  array: () => [1, 'two', { three: 3 }],
  map: () => new Map([['a', 1]]),
  date: () => new Date(5),
  error: () => new RangeError('inner'),
  number: () => 42,
  bool: () => true,
  bigint: () => 10n,
  nothing: () => null,
  undef: () => undefined,
  text: () => 'ab',
  empty: () => '',
  symbol: () => Symbol('s'),
  callable: () => () => 1,
  getter: () => ({ get inner() { return many(); } }),
};
const define = (key: string, descriptor: any) =>
  Object.defineProperty(new TypeError('m'), key, descriptor);

const cases: Record<string, () => any> = {};
for (const key of ['message', 'stack', 'extra']) {
  for (const kind in kinds) {
    cases[`${key} ${kind}`] = () => define(key, { value: kinds[kind](), writable: true, configurable: true });
  }
  cases[`${key} read object`] = () => define(key, { get() { return { get size() { return many(); } }; }, configurable: true });
  cases[`${key} read text`] = () => define(key, { get() { return 's' + many(); }, configurable: true });
  cases[`${key} read symbol`] = () => define(key, { get() { return Symbol('q'); }, configurable: true });
  cases[`${key} read throws`] = () => define(key, { get() { throw new Error('no'); }, configurable: true });
  if (key !== 'stack') cases[`${key} inherited`] = () => {
    const error: any = new TypeError('m');
    delete error[key];
    return Object.setPrototypeOf(error, Object.create(TypeError.prototype, {
      [key]: { value: { get inner() { return many(); } } },
    }));
  };
}
cases['message assigned'] = () => Object.assign(new TypeError('m'), { message: { z: 1 } });
cases['stack assigned'] = () => Object.assign(new TypeError('m'), { stack: { z: 1 } });
cases['cause message'] = () => new Error('m', { cause: Object.assign(new RangeError('c'), { message: { z: 1 } }) });
cases['cause stack'] = () => new Error('m', { cause: Object.assign(new RangeError('c'), { stack: { z: 1 } }) });
cases['shared'] = () => {
  const one = { a: 1 };
  return Object.assign(new Error('m'), { message: one, extra: one });
};
cases['name'] = () => {
  class Named extends Error { name = 'Named'; }
  return new Named('m');
};

function show(value: any): string {
  if (value === null || value === undefined) return String(value);
  if (typeof value === 'string') return JSON.stringify(value.split('\n')[0]);
  if (typeof value !== 'object') return typeof value + ' ' + String(value);
  if (value instanceof Map) return 'Map ' + JSON.stringify([...value]);
  if (value instanceof Date) return 'Date ' + value.getTime();
  if (value instanceof Error) return value.constructor.name + ' ' + show(value.message);
  return JSON.stringify(value);
}
function flags(error: any, key: string): string {
  const found = Object.getOwnPropertyDescriptor(error, key);
  return found ? `${found.enumerable} ${found.writable} ${found.configurable}` : 'none';
}

if (isMainThread) {
  const run = (name: string) => new Promise<void>((resolve) => {
    const worker = new Worker(new URL(import.meta.url), { workerData: name });
    worker.on('error', (error: any) => {
      const own = name.startsWith('message') || name === 'shared' ? 'message' : 'extra';
      console.log(name, '|', error instanceof Error, error.constructor.name, error.name, '| message', show(error.message), '| extra', show(error.extra), '|', flags(error, own));
      if (name.startsWith('stack')) console.log('  stack', show(error.stack));
      if (error.cause) console.log('  cause', show(error.cause), '|', name === 'cause stack' ? show(error.cause.stack) : '');
      if (name === 'shared') console.log('  one object', error.message === error.extra);
    });
    worker.on('exit', (code) => {
      console.log('  exit', code);
      resolve();
    });
  });
  for (const name in cases) await run(name);
  for (const kind of ['object', 'array', 'number', 'symbol', 'callable', 'text', 'getter']) {
    const copy: any = structuredClone(cases[`stack ${kind}`]());
    console.log('clone', kind, copy instanceof TypeError, copy.message, show(copy.stack));
  }
  let reads = 0;
  const listed = define('message', { get() { reads++; return 'read'; }, configurable: true });
  console.log('names', Object.getOwnPropertyNames(listed).includes('message'), Object.hasOwn(listed, 'message'), reads);
} else {
  throw cases[workerData]();
}
