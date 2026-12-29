// Application-independent regression for real child-pipe EOF before iteration.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { prepareRequireRuntime } from '../../../scripts/test/require_runtime.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
prepareRequireRuntime(root);
const compiler = process.env.PERRY_BIN ?? path.join(root, 'target/perry-dev/perry');
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'perry-child-late-iterator-'));
const env = { ...process.env, PERRY_TEST_CHILD_EXECUTABLE: process.execPath,
  PERRY_TEST_MISSING_CHILD: path.join(work, 'definitely-absent-child') };
if (env.PERRY_TEST_WASM === '1' && env.PERRY_RUNTIME_DIR) delete env.PERRY_WORKSPACE_ROOT;
let passed = false;
function run(name, executable, args, timeout, extraEnv = {}) {
  const result = spawnSync(executable, args, { cwd: work, env: { ...env, ...extraEnv },
    encoding: 'utf8', timeout, maxBuffer: 8 * 1024 * 1024 });
  fs.writeFileSync(path.join(work, `${name}.log`), `${result.stdout ?? ''}${result.stderr ?? ''}`);
  if (result.error || result.status !== 0) {
    throw new Error(`${name}: ${result.error ?? result.status} (signal ${result.signal ?? 'none'})\n` +
      `${result.stdout ?? ''}${result.stderr ?? ''}`);
  }
  return result.stdout;
}
try {
  for (const [fixture, expected] of [
    ['main', 'PASS: child stdout/stderr late async iterators\n'],
    ['failed-spawn', 'PASS: failed child output collectors\n'],
  ]) {
    const source = path.join(root, `tests/integration/modules/child_output_late_iterator/${fixture}.js`);
    if (run(`node-${fixture}`, process.execPath, [source], 15000) !== expected) throw new Error('Node witness missing');
    for (const opt of ['0', 's', 'z']) {
      const label = `${fixture}-O${opt}`;
      const output = path.join(work, `native-${label}${process.platform === 'win32' ? '.exe' : ''}`);
      run(`compile-${label}`, compiler, ['compile', source, '-o', output,
        '--cache-dir', path.join(work, `cache-${label}`), '--platform', 'bun',
        '--no-auto-optimize', '--no-color', ...(env.PERRY_TEST_WASM === '1' ? ['--enable-wasm-runtime'] : [])],
        120000, { PERRY_LL_OPT_LEVEL: opt });
      if (run(`native-${label}`, output, [], 15000) !== expected) throw new Error(`${label} witness mismatch`);
      console.log(`PASS child-output-late-iterator ${label}`);
    }
  }
  passed = true;
} finally {
  if (passed) fs.rmSync(work, { recursive: true });
  else console.error(`Retained regression diagnostics: ${work}`);
}
