import fs from 'node:fs';
import fsp from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fwe-'));
const f = path.join(dir, 'f');
const hex = () => { const s = fs.readFileSync(f).toString('hex'); return s; };
const P = (g: (cb: any) => void) => new Promise<string>((r) => { try { g((...a: any[]) => r(a[0] ? a[0].code : 'ok ' + a.slice(1).map((x) => typeof x === 'string' ? x : '' + x).join())); } catch (e: any) { r('throw ' + e.code); } });
const texts: [string, string][] = [['hex', '61627a'], ['base64', 'w6nDqQ=='], ['base64url', '-_-_'], ['latin1', 'é€'], ['binary', 'éx'], ['ascii', 'éa'], ['utf16le', 'hé'], ['ucs2', 'añ'], ['ucs-2', 'ab'], ['utf-16le', 'ab'], ['utf8', 'hñé'], ['UTF-8', 'é'], ['HEX', '6162']];
for (const [enc, text] of texts as [any, string][]) {
  const out: string[] = [enc];
  const reset = () => fs.writeFileSync(f, '....');
  let fd: number, n: any;
  reset(); fd = fs.openSync(f, 'r+'); n = fs.writeSync(fd, text, 1, enc); fs.closeSync(fd); out.push('sync', n, hex());
  reset(); fd = fs.openSync(f, 'r+'); n = fs.writeSync(fd, text, null, enc); n += fs.writeSync(fd, text, undefined, enc); fs.closeSync(fd); out.push('syncnull', n, hex());
  reset(); fd = fs.openSync(f, 'r+'); out.push('cb', await P((cb) => fs.write(fd, text, 1, enc, cb)), hex()); fs.closeSync(fd);
  reset(); fd = fs.openSync(f, 'r+'); out.push('cbnull', await P((cb) => fs.write(fd, text, null, enc, cb)), hex()); fs.closeSync(fd);
  reset(); fd = fs.openSync(f, 'r+'); out.push('cb3', await P((cb) => fs.write(fd, text, cb)), await P((cb) => fs.write(fd, text, 2, cb)), hex()); fs.closeSync(fd);
  reset(); { const h = await fsp.open(f, 'r+'); const r: any = await h.write(text, 1, enc); out.push('fh', r.bytesWritten, '' + (r.buffer === text), hex()); await h.close(); }
  reset(); { const h = await fsp.open(f, 'r+'); const r: any = await h.write(text, null, enc); out.push('fhnull', r.bytesWritten, hex()); await h.close(); }
  fs.writeFileSync(f, text, enc); out.push('wfs', hex()); fs.appendFileSync(f, text, { encoding: enc }); out.push('afs', hex());
  out.push(await P((cb) => fs.writeFile(f, text, enc, cb)), hex(), await P((cb) => fs.appendFile(f, text, enc, cb)), hex());
  await fsp.writeFile(f, text, enc); out.push('pwf', hex()); await fsp.appendFile(f, text, enc); out.push(hex());
  { const h = await fsp.open(f, 'w'); await h.writeFile(text, enc); await h.appendFile(text, { encoding: enc }); out.push('fhwf', hex()); await h.close(); }
  await new Promise((r) => { const w = fs.createWriteStream(f, enc); w.write(text); w.write(text, enc); w.end(text, r); }); out.push('ws', hex());
  console.log(out.join(' '));
}
{ fs.writeFileSync(f, ''); const fd = fs.openSync(f, 'r+');
  const t = (n: string, g: () => any) => { try { console.log(n, g(), hex()); } catch (e: any) { console.log(n, 'throws', e.code, e.message); } };
  t('bad enc', () => fs.writeSync(fd, 'ab', 0, 'nope' as any));
  t('odd hex', () => fs.writeSync(fd, 'abc', 0, 'hex'));
  t('num enc', () => fs.writeSync(fd, 'ab', 0, 5 as any));
  t('str pos', () => fs.writeSync(fd, 'ab', 'hex' as any));
  t('buffer enc', () => fs.writeSync(fd, 'ab', 0, 'buffer' as any));
  t('float pos', () => fs.writeSync(fd, 'ab', 1.5 as any));
  t('neg pos', () => fs.writeSync(fd, 'ab', -1));
  t('cb no fn', () => fs.write(fd, 'ab', 0, 'utf8', undefined as any));
  t('cb nothing', () => (fs as any).write(fd, 'ab'));
  t('num data', () => fs.writeSync(fd, 5 as any));
  for (const e of ['nope', 'hex', 5, undefined, null] as any[]) console.log('cb', e, await P((cb) => fs.write(fd, 'abc', 0, e, cb)), hex());
  const h = await fsp.open(f, 'r+'); for (const e of ['nope', 'hex', 5, undefined, null] as any[]) { try { console.log('fh', e, (await h.write('abc', 0, e)).bytesWritten, hex()); } catch (x: any) { console.log('fh', e, x.code); } } await h.close(); }
fs.rmSync(dir, { recursive: true });
