// parity-gc: stress
// The error that ends an fs.promises.glob iterator belongs to the iterator
// until the first next() rejects with it.
import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import * as os from "node:os";
import * as path from "node:path";

function churn(n: number): number {
  let total = 0;
  for (let i = 0; i < n; i++) {
    const row = { i, name: "row" + i, list: [i, i + 1, i + 2] };
    total += row.list.length + row.name.length;
  }
  return total;
}

class Refused extends Error {
  detail: { code: string; parts: string[] };
  constructor(n: number) {
    super("refused " + n);
    this.name = "Refused";
    this.detail = { code: "E" + n, parts: ["a" + n, "b" + n] };
  }
}

function open(pattern: string, options: object): AsyncIterator<unknown> {
  const matches = fsp.glob(pattern, options) as unknown as AsyncIterable<unknown>;
  return matches[Symbol.asyncIterator]();
}

async function report(iterator: AsyncIterator<unknown>): Promise<void> {
  try {
    const step = await iterator.next();
    console.log("no error", step.done);
  } catch (error) {
    const seen = error as Refused & { code?: string };
    console.log(seen.name, seen.code, seen.detail ? seen.detail.code + seen.detail.parts.join("+") : "-");
  }
}

async function main(): Promise<void> {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "perry-glob-kept-"));
  fs.mkdirSync(path.join(root, "a", "b"), { recursive: true });
  const thrown: AsyncIterator<unknown>[] = [];
  const invalid: AsyncIterator<unknown>[] = [];
  for (let n = 0; n < 8; n++) {
    thrown.push(
      open("*/*", {
        cwd: root,
        exclude(): boolean {
          throw new Refused(n);
        },
      }),
    );
    invalid.push(open(n as unknown as string, { cwd: root }));
  }
  console.log("churn", churn(20000));
  for (const iterator of thrown) await report(iterator);
  for (const iterator of invalid) await report(iterator);
  fs.rmSync(root, { recursive: true, force: true });
}

main();
