import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const compiler = process.env.PERRY_BIN ?? path.join(root, 'target/perry-dev/perry');

export function verifyFacts(fixture) {
  const dir = path.join(root, 'tests/integration/modules', fixture);
  const source = path.join(dir, 'main.js');
  const oracle = spawnSync(process.execPath, [source], { encoding: 'utf8', timeout: 15_000 });
  if (oracle.status !== 0) throw new Error('Node oracle failed: ' + (oracle.error ?? oracle.stderr));
  if (oracle.stdout.trim() !== 'string:str1') throw new Error('Unexpected oracle output: ' + oracle.stdout);

  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'perry-' + fixture + '-'));
  const windows = process.platform === 'win32';
  const output = path.join(work, windows ? fixture + '.exe' : fixture);
  try {
    const args = ['compile', source, '-o', output, '--cache-dir', path.join(work, 'cache'), '--no-color'];
    if (windows) args.push('--windows-subsystem', 'console');
    const compile = spawnSync(compiler, args, {
      cwd: dir,
      env: { ...process.env, PERRY_VERIFY_FACTS: '1', PERRY_ALLOW_PERRY_FEATURES: '1' },
      encoding: 'utf8', timeout: 300_000, maxBuffer: 8 * 1024 * 1024,
    });
    const buildLog = (compile.stdout ?? '') + (compile.stderr ?? '');
    fs.writeFileSync(output + '-compile.log', buildLog);
    if (compile.error || compile.status !== 0) {
      throw new Error('Compilation failed: ' + (compile.error ?? compile.status) + '\n' + buildLog);
    }
    const run = spawnSync(output, [], { cwd: work, encoding: 'utf8', timeout: 15_000 });
    const runLog = (run.stdout ?? '') + (run.stderr ?? '');
    fs.writeFileSync(output + '-run.log', runLog);
    if (run.status !== 0 || run.stdout !== oracle.stdout || runLog.includes('PERRY_FALSE_PROOF')) {
      throw new Error('Native regression failed: ' + (run.error ?? run.status) + '\n' + runLog);
    }
  } catch (error) {
    console.error('Retained regression diagnostics: ' + work);
    throw error;
  }
  fs.rmSync(work, { recursive: true });
  console.log('PASS ' + fixture);
}
