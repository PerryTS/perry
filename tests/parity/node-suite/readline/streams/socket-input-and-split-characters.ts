import readline from 'node:readline';
import net from 'node:net';
import { Readable, PassThrough } from 'node:stream';
const go = (chunks: (string | Buffer)[], label: string) => new Promise<void>((done) => {
  const server = net.createServer((s) => {
    const rl = readline.createInterface({ input: s, crlfDelay: Infinity });
    rl.on('line', (l) => console.log(label, 'line', JSON.stringify(l)));
    rl.on('close', () => { console.log(label, 'close'); server.close(() => done()); });
  });
  server.listen(0, async () => { const c = net.connect((server.address() as any).port); c.setNoDelay(true); c.on('close', () => {}); for (const x of chunks) { c.write(x); await new Promise((r) => setTimeout(r, 15)); } c.end(); });
});
await go(['one\ntwo\n'], 'net');
await go(['a\r', '\nb', 'c\n', 'tail'], 'split');
const e = Buffer.from('ñ€😀\nx😀');
await go([e.subarray(0, 1), e.subarray(1, 3), e.subarray(3, 7), e.subarray(7, 11), e.subarray(11, 13), e.subarray(13)], 'utf8');
{ // async iteration on a client socket
  const server = net.createServer((s) => s.end('l1\nl2\nl3')); await new Promise<void>((r) => server.listen(0, r));
  const c = net.connect((server.address() as any).port); for await (const l of readline.createInterface({ input: c })) console.log('iter', l); server.close(); }
for (const mk of [() => Readable.from([...e].map((b) => Buffer.from([b]))), () => { const p = new PassThrough(); for (const b of e) p.write(Buffer.from([b])); p.end(); return p; }]) {
  await new Promise<void>((r) => { const rl = readline.createInterface({ input: mk() }); rl.on('line', (l) => console.log('bytes', l)); rl.on('close', () => { console.log('close'); r(); }); });
}
{ const rl = readline.createInterface({ input: Readable.from([Buffer.from([0x61, 0xe2, 0x82])]) }); rl.on('line', (l) => console.log('cut', JSON.stringify(l))); await new Promise((r) => rl.on('close', r)); }
{ const p = new PassThrough(); const rl = readline.createInterface({ input: p }); const it = (async () => { for await (const l of rl) console.log('pt', l); })(); p.write(e.subarray(0, 4)); setTimeout(() => p.end(e.subarray(4)), 5); await it; }
{ const p = new PassThrough(); const rl = readline.createInterface({ input: p }); const q = new Promise<string>((r) => rl.question('', r)); p.write(e.subarray(0, 4)); p.write(e.subarray(4)); console.log('q', await q); rl.close(); }
