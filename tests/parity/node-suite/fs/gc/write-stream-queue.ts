// parity-env: PERRY_GC_SCHEDULE_SEED=18473 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=1 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// The writes a file stream has accepted, their callbacks and a pending close
// survive collections between its fs requests.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wsq-'));
const churn = () => Array.from({ length: 50 }, (_, i) => ({ text: `x${i}` })).length;
const closed = (w: fs.WriteStream) => new Promise<void>((r) => w.on('close', r));
for (const corked of [false, true]) {
  const file = path.join(dir, `f${corked}`);
  const w = fs.createWriteStream(file);
  let ok = 0;
  if (corked) w.cork();
  for (let i = 0; i < 40; i++) w.write(`line ${i} ñ\n`, (err) => { churn(); if (!err) ok++; });
  w.end(() => churn());
  w.close();
  await closed(w);
  const lines: string[] = [];
  for await (const line of readline.createInterface({ input: fs.createReadStream(file, { highWaterMark: 7 }) })) { churn(); lines.push(line); }
  console.log(corked, ok, lines.length, lines[0], lines[39]);
}
for (const error of [undefined, new Error('boom')]) {
  const file = path.join(dir, 'destroyed');
  const w = fs.createWriteStream(file);
  const log: string[] = [];
  w.on('error', (e: any) => log.push(e.code ?? e.message));
  await new Promise((r) => w.on('open', r));
  for (let i = 0; i < 4; i++) w.write(`${i}`, (e: any) => { churn(); log.push(`${i} ${e?.code ?? e?.message}`); });
  w.destroy(error);
  churn();
  await closed(w);
  console.log(log.join(), fs.readFileSync(file, 'utf8'));
}
fs.rmSync(dir, { recursive: true });
