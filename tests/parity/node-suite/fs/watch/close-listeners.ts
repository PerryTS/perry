// parity-env: PHEAP_CMARK=0 PHEAP_STRESS=everyalloc PHEAP_POISON=1
// Closing a watcher runs its 'close' listeners, also when nothing but the
// watcher names them and closing it releases an abort signal first.
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'watch-close-'));
const seen: number[] = [];

function watch(i: number) {
  const controller = new AbortController();
  const watcher = fs.watch(dir, { signal: controller.signal, persistent: false });
  const word = 'close ' + i;
  watcher.on('close', () => {
    if (word === 'close ' + i) seen.push(i);
  });
  return watcher;
}

const watchers: any[] = [];
for (let i = 0; i < 30; i++) watchers.push(watch(i));
for (const watcher of watchers) watcher.close();

setTimeout(() => {
  console.log('closed', seen.length, seen.sort((a, b) => a - b).join(' '));
  fs.rmSync(dir, { recursive: true });
}, 50);
