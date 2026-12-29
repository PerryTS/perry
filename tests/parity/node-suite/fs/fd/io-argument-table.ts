// Every way to say which bytes a read or a write moves, and where: the offset,
// the length and the position alone and together, the options object and the
// string forms, over the callback, sync, promisified and FileHandle calls.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { promisify } from 'node:util';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fio-'));
process.on('exit', () => fs.rmSync(dir, { recursive: true, force: true }));
const file = path.join(dir, 'f');
fs.writeFileSync(file, '');
// NTFS writes 4 GB of zeros below position 2 ** 32, unless the file is sparse.
if (process.platform === 'win32') execFileSync('fsutil', ['sparse', 'setflag', file]);
const show = (value: any): string =>
  typeof value === 'bigint' ? value + 'n'
  : typeof value === 'function' ? 'fn'
  : ArrayBuffer.isView(value) ? value.constructor.name + value.byteLength
  : Array.isArray(value) ? '[' + value.map(show) + ']'
  : value && typeof value === 'object' ? '{' + Object.entries(value).map(([k, v]) => k + ':' + show(v)) + '}'
  : typeof value === 'string' ? JSON.stringify(value) : String(value);
const failure = (error: any) => `${error.name} ${error.code} ${error.message}`;

type Call = (fd: number, handle: any, data: any, args: any[]) => any;
const byCallback = (method: any): Call => (fd, _handle, data, args) =>
  new Promise((resolve) => {
    let returned = false;
    const done = (error: any, count: any, given: any) =>
      resolve(error ? `${failure(error)} ${count} ${given === data}` : `${returned ? '' : 'early '}${error} ${count} ${given === data}`);
    try {
      method(fd, data, ...args, done);
    } catch (error) {
      resolve('throws ' + failure(error));
    }
    returned = true;
  });
const settled = async (make: () => any, data: any) => {
  let promise: any;
  try {
    promise = make();
  } catch (error) {
    return 'throws ' + failure(error);
  }
  try {
    const result = await promise;
    return Object.entries(result).map(([key, value]) => `${key}=${value === data ? 'same' : show(value)}`).join();
  } catch (error) {
    return 'rejects ' + failure(error);
  }
};
const bySync = (method: any): Call => (fd, _handle, data, args) => {
  try {
    return String(method(fd, data, ...args));
  } catch (error) {
    return 'throws ' + failure(error);
  }
};
const byPromise = (method: any): Call => (fd, _handle, data, args) =>
  settled(() => method(fd, data, ...args), data);
const byHandle = (name: string): Call => (_fd, handle, data, args) =>
  settled(() => handle[name](data, ...args), data);

const forms = (name: string): [string, Call][] => [
  [name, byCallback((fs as any)[name])],
  [name + 'Sync', bySync((fs as any)[name + 'Sync'])],
  ['promisified ' + name, byPromise(promisify((fs as any)[name]))],
  ['handle.' + name, byHandle(name)],
];

// What the call did: its result, the file, the buffer, and the file position.
const run = async (name: string, call: Call, make: () => any, args: any[]) => {
  // Opening with 'w' would make the file dense again.
  fs.truncateSync(file);
  fs.writeFileSync(file, '0123456789', { flag: 'r+' });
  const handle = await fsp.open(file, 'r+');
  const data = make();
  const result = await call(handle.fd, handle, data, args);
  const next = Buffer.alloc(1);
  const left = fs.readSync(handle.fd, next, 0, 1, null) ? next.toString() : 'end';
  await handle.close();
  const bytes = (Array.isArray(data) ? data : [data]).map((view: any) =>
    ArrayBuffer.isView(view) ? Buffer.from(view.buffer, view.byteOffset, view.byteLength).toString('latin1').replaceAll('\0', '.') : show(view));
  const size = fs.statSync(file).size;
  const content = size > 64 ? 'size ' + size : fs.readFileSync(file, 'latin1').replaceAll('\0', '.');
  console.log(`${name}(${[data, ...args].map(show)}): ${result} | ${content} ${bytes} next=${left}`);
};

function given() {}
const odd: any[] = [undefined, null, 0, 2, 8, 9, -1, 1.5, NaN, Infinity, 2 ** 32, 2 ** 53, '1', '', true, 2n, -1n, [], given];
const lists: any[][] = [[]];
for (const value of odd) {
  lists.push([value], [value, 3, null], [1, value], [1, value, 4], [1, 3, value], [value, undefined, 4]);
  for (const key of ['offset', 'length', 'position']) lists.push([{ [key]: value }]);
}
lists.push([{}], [{}, 2, 3], [{ offset: 1, length: 2, position: 3 }], [{ offset: 1, length: 2, position: 3 }, 5, 6]);
lists.push([{ offset: 2, length: 7 }], [{ offset: 8, length: 0 }], [1, 3, 2n ** 63n], [1, 3, -2n], [1, 3, 9], [1, 3, 10], [1, 3, 99]);
lists.push([null, 3, 4], [undefined, undefined, undefined], [2, 30, null], [8], [0, 8, 0], [7, 1, 9]);

const make = () => Buffer.from('abcdefgh');
for (const [name, call] of [...forms('write'), ...forms('read')]) {
  for (const args of lists) await run(name, call, make, args);
}

const texts: any[][] = [[], [undefined], [null], [2], [-1], [1.5], [NaN], ['hex'], [2n], [20], [true], [{}],
  [2, 'latin1'], [null, 'hex'], [2, undefined], [2, null], [2, 'nope'], ['utf8', 'hex'], [2, 'latin1', 7]];
for (const [name, call] of forms('write')) {
  for (const args of texts) await run(name, call, () => '6162', args);
}

const kinds: (() => any)[] = [
  () => new Uint16Array(new Uint8Array([97, 98, 99, 100]).buffer),
  () => new DataView(new Uint8Array([97, 98, 99]).buffer, 1),
  () => new Uint8Array([97, 98, 99, 100]).subarray(1, 3),
  () => Buffer.alloc(0),
  () => new Uint8Array(4).buffer, () => undefined, () => null, () => 5, () => ({}), () => ['a'],
];
for (const [name, call] of [...forms('write'), ...forms('read')]) {
  for (const kind of kinds) for (const args of [[], [1], [0, 1], [0, 0], [{ offset: 1 }]]) await run(name, call, kind, args);
}

const vectors: (() => any)[] = [
  () => [Buffer.from('ab'), new Uint8Array([99])], () => [], () => [Buffer.alloc(0)], () => [Buffer.from('ab'), 'c'], () => 'ab', () => undefined,
];
for (const [name, call] of [...forms('writev'), ...forms('readv')]) {
  for (const vector of vectors) for (const position of odd) await run(name, call, vector, [position]);
  for (const vector of vectors) await run(name, call, vector, []);
}

// The reads that bring their own buffer.
const filled = (buffer: any) => `${show(buffer)} ${buffer.subarray(0, 12).toString('latin1').replaceAll('\0', '.')}`;
for (const options of [undefined, null, {}, { length: 3 }, { position: 4 }, { position: 4n, length: 2 }, { offset: 2 }, { length: 20000 },
  { buffer: undefined, length: 2 }, { buffer: Buffer.from('xyz'), offset: 1 }, [], 'ab', 5] as any[]) {
  const handle = await fsp.open(file, 'r');
  const outcome = async (make: () => any) => {
    try {
      const { bytesRead, buffer } = await make();
      return bytesRead + ' ' + filled(buffer);
    } catch (error) {
      return failure(error);
    }
  };
  console.log('read', show(options), await outcome(() => new Promise((resolve, reject) =>
    fs.read(handle.fd, options, (error: any, bytesRead: any, buffer: any) => (error ? reject(error) : resolve({ bytesRead, buffer }))))));
  console.log('handle.read', show(options), await outcome(() => handle.read(options)));
  await handle.close();
}
{
  const handle = await fsp.open(file, 'r');
  console.log('read()', filled((await promisify(fs.read as any)(handle.fd) as any).buffer));
  await handle.close();
}

// The sync calls written out, which take another way through the compiler.
{
  const fd = fs.openSync(file, 'w+');
  const data = make();
  console.log(fs.writeSync(fd, data), fs.writeSync(fd, data, 6), fs.writeSync(fd, data, 1, 2), fs.writeSync(fd, data, 1, 2, 0));
  console.log(fs.writeSync(fd, data, { offset: 7 }), fs.writeSync(fd, '6162', 1, 'hex'), fs.readFileSync(file, 'latin1'));
  const read = (...counts: number[]) => console.log(counts.join(), data.toString());
  read(fs.readSync(fd, data));
  read(fs.readSync(fd, data, { offset: 2, length: 3, position: 0 }));
  read(fs.readSync(fd, data, 5, 2, 0));
  read(fs.readSync(fd, data, undefined, 3, 4n));
  fs.closeSync(fd);
  const again = fs.openSync(file, 'r');
  read(fs.readSync(again, data, 1, 1), fs.readSync(again, data, 6, 2), fs.readSync(again, data, null as any));
  fs.closeSync(again);
}

// A descriptor that cannot do it, and one that is closed.
for (const [flags, name] of [['r', 'write'], ['w', 'read'], ['r', 'writev'], ['w', 'readv']]) {
  for (const [form, call] of forms(name)) {
    const handle = await fsp.open(file, flags);
    const data = name.endsWith('v') ? [make()] : make();
    console.log(flags, form, await call(handle.fd, handle, data, []));
    const fd = handle.fd;
    await handle.close();
    if (!form.startsWith('handle')) console.log('closed', form, await call(fd, handle, data, []));
    if (!form.startsWith('handle')) console.log('fd "x"', form, await call('x' as any, handle, data, []));
  }
}
