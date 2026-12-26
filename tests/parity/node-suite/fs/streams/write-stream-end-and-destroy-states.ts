import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Duplex } from 'node:stream';
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fws-'));
const wait = () => new Promise<void>((r) => setTimeout(r, 40));
const show = (e: any) => (e ? `${e.code ?? e.name}:${e.code ? e.syscall ?? '' : e.message}` : 'ok');
async function run(name: string, opts: any, body: (w: any, log: (s: string) => void) => unknown) {
  const file = path.join(dir, name.replace(/\W/g, '-'));
  const events: string[] = [];
  const log = (s: string) => void events.push(s);
  const w: any = fs.createWriteStream(file, opts);
  for (const ev of ['open', 'ready', 'finish', 'close', 'drain']) w.on(ev, () => log(ev));
  w.on('error', (e: any) => log('error ' + show(e)));
  try { await body(w, log); } catch (e: any) { log('throw ' + show(e)); }
  await wait();
  let text = '<none>';
  try { text = JSON.stringify(fs.readFileSync(file, 'latin1').slice(0, 60)); } catch {}
  console.log(name, '|', events.join(', '), '|', text, '|', w.destroyed, w.closed, w.writableEnded, w.writableFinished, w.writableLength, w.bytesWritten, show(w.errored), w.writable, w.pending, w.fd);
}
const cb = (log: any, n: string) => (e: any) => log(n + ' ' + show(e));
const opened = (w: any) => new Promise((r) => w.once('open', r));
await run('opening destroy', {}, (w, log) => { w.write('kept', cb(log, 'a')); w.destroy(); });
await run('opening destroy err', {}, (w, log) => { w.write('kept', cb(log, 'a')); w.destroy(new Error('boom')); });
await run('opened destroy', {}, async (w, log) => { await opened(w); w.write('kept', cb(log, 'a')); w.destroy(); });
await run('writing queue destroy', {}, async (w, log) => { await opened(w); w.write('one', cb(log, 'a')); w.write('two', cb(log, 'b')); w.write('three', cb(log, 'c')); w.destroy(); });
await run('writing queue destroy err', {}, async (w, log) => { await opened(w); w.write('one', cb(log, 'a')); w.write('two', cb(log, 'b')); w.destroy(new Error('boom')); });
await run('corked destroy', {}, async (w, log) => { await opened(w); w.cork(); w.write('one', cb(log, 'a')); w.write('two', cb(log, 'b')); w.destroy(); });
await run('cork uncork', {}, async (w, log) => { await opened(w); w.cork(); w.cork(); w.write('one', cb(log, 'a')); log('corked ' + w.writableCorked); w.uncork(); await wait(); log('still'); w.write('two', cb(log, 'b')); w.uncork(); await wait(); w.end(); });
await run('cork end', {}, async (w, log) => { w.cork(); w.write('one', cb(log, 'a')); w.write('two', cb(log, 'b')); w.end('x', cb(log, 'e')); });
await run('end destroy', {}, async (w, log) => { await opened(w); w.write('one', cb(log, 'a')); w.end('two', cb(log, 'e')); w.destroy(); });
await run('end destroy opening', {}, async (w, log) => { w.write('one', cb(log, 'a')); w.end('two', cb(log, 'e')); w.destroy(); });
await run('write after end', {}, async (w, log) => { w.end('x', cb(log, 'e')); log('ret ' + w.write('late', cb(log, 'late'))); });
await run('write after end opened', {}, async (w, log) => { await opened(w); w.end('x', cb(log, 'e')); w.write('late', cb(log, 'late')); });
await run('write after finish', {}, async (w, log) => { w.end('x'); await wait(); w.write('late', cb(log, 'late')); w.end(cb(log, 'end2')); });
await run('close before end', {}, async (w, log) => { w.write('x', cb(log, 'a')); w.close(cb(log, 'close cb')); });
await run('close no autoclose', { autoClose: false }, async (w, log) => { w.write('x', cb(log, 'a')); w.close(cb(log, 'close cb')); });
await run('end no autoclose', { autoClose: false }, async (w, log) => { w.write('x', cb(log, 'a')); w.end(cb(log, 'e')); await wait(); log('destroying'); w.destroy(); });
await run('no emitClose', { emitClose: false }, async (w, log) => { w.end('x'); });
await run('close twice', {}, async (w, log) => { w.close(cb(log, 'c1')); w.close(cb(log, 'c2')); await wait(); w.close(cb(log, 'c3')); });
await run('drain', { highWaterMark: 4 }, async (w, log) => { log('' + w.write('12345', cb(log, 'a')) + w.writableNeedDrain); await wait(); w.end(); });
await run('end twice', {}, async (w, log) => { w.end('a', cb(log, 'e1')); w.end(cb(log, 'e2')); });
await run('bad chunk', {}, async (w, log) => { try { w.write(5); } catch (e) { log(show(e)); } try { w.write(null); } catch (e) { log(show(e)); } try { w.write('a', 'nope'); } catch (e) { log(show(e)); } w.end(); });
await run('empty write', {}, async (w, log) => { w.write('', cb(log, 'a')); w.end(); });
await run('mid destroy in cb', {}, async (w, log) => { w.write('a', () => { log('a'); w.write('b', cb(log, 'b')); w.destroy(); }); });
await run('start', { start: 3, flags: 'w' }, async (w) => { w.write('ab'); w.write('cd'); w.end(); });
await run('append', { flags: 'a' }, async (w) => { w.write('ab'); w.write('cd'); w.end(); });
await run('encodings', { encoding: 'hex' }, async (w) => { w.write('6162'); w.setDefaultEncoding('base64'); w.write('YWI='); w.write('é', 'latin1'); w.write('hi', 'utf16le'); w.end('7a7a', 'hex'); });
{
  const file = path.join(dir, 'ro'); fs.writeFileSync(file, 'ro');
  const fd = fs.openSync(file, 'r');
  await new Promise<void>((r) => { const w: any = fs.createWriteStream('', { fd }); w.on('error', (e: any) => { console.log('readonly', e.code, e.syscall, e.errno, e.message); }); w.on('close', () => { console.log('close', w.destroyed); r(); }); w.write('x', (e: any) => console.log('cb', e?.code)); w.end(); });
  const missing: any = fs.createWriteStream(path.join(dir, 'no/such'));
  await new Promise<void>((r) => { missing.on('error', (e: any) => console.log('missing', e.code, e.syscall)); missing.on('close', () => { console.log('close'); r(); }); missing.write('x', (e: any) => console.log('cb', e?.code)); missing.end((e: any) => console.log('end', e?.code)); });
}
{
  const file = path.join(dir, 'dup'); const w = fs.createWriteStream(file); const d = Duplex.from(w as any);
  d.on('error', (e: any) => console.log('dup error', e.code)); d.on('close', () => console.log('dup close'));
  d.write('kept'); d.end(); d.write('late', (e: any) => console.log('late', e?.code)); await wait(); console.log('dup', fs.readFileSync(file, 'utf8'));
}
fs.rmSync(dir, { recursive: true });
