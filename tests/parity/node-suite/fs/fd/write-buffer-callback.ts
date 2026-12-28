// fs.write(fd, view, callback) writes the whole view, whatever its kind.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fwb-'));
const file = path.join(dir, 'f');
const bytes = new Uint8Array([97, 98, 99, 100, 101, 102, 103, 104]);
const views: [string, any][] = [
  ['Buffer', Buffer.from('abcd')],
  ['Uint8Array', bytes],
  ['subarray', bytes.subarray(2, 5)],
  ['Uint16Array', new Uint16Array(bytes.buffer, 2, 2)],
  ['DataView', new DataView(bytes.buffer, 1, 3)],
  ['empty', Buffer.alloc(0)],
];
for (const [name, view] of views) {
  const fd = fs.openSync(file, 'w');
  for (const round of [1, 2]) {
    await new Promise<void>((done) => {
      fs.write(fd, view, (err, written, given) => {
        console.log(name, round, err, written, given === view, fs.readFileSync(file, 'latin1'));
        done();
      });
    });
  }
  fs.closeSync(fd);
}
const readOnly = fs.openSync(file, 'r');
await new Promise<void>((done) => {
  fs.write(readOnly, Buffer.from('x'), (err: any) => {
    console.log('read-only', err.code, err.syscall);
    done();
  });
});
fs.closeSync(readOnly);
fs.rmSync(dir, { recursive: true });
