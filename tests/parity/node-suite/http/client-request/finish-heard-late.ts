// Whoever asks for the end of a request after its last write still hears it.
import http from 'node:http';
const server = http.createServer((q, s) => { q.resume(); q.on('end', () => s.end('ok')); });
server.listen(0, '127.0.0.1', async () => {
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const port = (server.address() as any).port;
  const run = (name: string, f: (r: http.ClientRequest, log: (s: string) => void) => void) => new Promise<void>((done) => {
    const out: string[] = [];
    const log = (s: string) => out.push(s);
    const req = http.request({ host: '127.0.0.1', port, method: 'POST', agent }, (res) => {
      log('response ' + req.writableFinished);
      res.resume();
      res.on('end', () => setTimeout(() => { log('after ' + req.writableFinished); console.log(name, out.join(', ')); done(); }, 5));
    });
    req.on('error', (e: any) => { log('error ' + e.code); });
    if (name.startsWith('destroy')) req.on('close', () => setTimeout(() => { log('gone ' + req.writableFinished); console.log(name, out.join(', ')); done(); }, 5));
    f(req, log);
  });
  const on = (r: any, log: any) => { r.on('finish', () => log('finish ' + r.writableFinished)); };
  await run('warm', (r) => r.end('a'));
  await run('plain', (r, log) => { r.end('a'); log('sync ' + r.writableFinished); });
  await run('after end', (r, log) => { r.end('a'); on(r, log); });
  await run('tick', (r, log) => { r.on('socket', () => process.nextTick(() => { log('tick ' + r.writableFinished); on(r, log); })); r.end('a'); });
  await run('micro', (r, log) => { r.on('socket', () => Promise.resolve().then(() => { log('micro ' + r.writableFinished); on(r, log); })); r.end('a'); });
  await run('end cb tick', (r, log) => { r.on('socket', () => process.nextTick(() => r.end(() => log('cb')))); r.end('a'); });
  await run('end later', (r, log) => { r.on('socket', () => setTimeout(() => { r.end('a'); log('sync ' + r.writableFinished); r.once('finish', () => log('finish')); r.end((e: any) => log('cb ' + (e?.code ?? e))); }, 5)); });
  await run('late end cb', (r, log) => { r.end('a'); r.on('response', () => r.end((e: any) => log('cb ' + e?.code))); });
  await run('late listener', (r, log) => { r.end('a'); r.on('response', () => on(r, log)); });
  await run('destroy tick', (r, log) => { r.on('socket', () => process.nextTick(() => { log('tick ' + r.writableFinished); r.destroy(); })); r.end('a'); });
  await run('big', (r, log) => { r.end('x'.repeat(8000000)); on(r, log); });
  await run('big unheard', (r) => { r.end('x'.repeat(8000000)); });
  await run('again', (r) => { r.write('x'); r.end('a'); });
  agent.destroy(); server.close();
});
