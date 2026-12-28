// A `case` reads what an earlier `case` declared, in functions that suspend: with
// the suspension before the `switch`, or between the declaration and the read.
type Body = (op: number, out: any[]) => any;
function collect(k: number): number[] { const res: number[] = []; for (let i = 0; i < k; i++) res.push(i * 2); return res; }

function* arrowGeneratorWhole(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); case 1: out.push(v(5)); } }
function* arrowGeneratorSplit(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); yield 0; case 1: yield 0; out.push(v(5)); } }
async function arrowAsyncWhole(op: number, out: any[]): any { await 0; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); case 1: out.push(v(5)); } }
async function arrowAsyncSplit(op: number, out: any[]): any { await 0; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); await 0; case 1: await 0; out.push(v(5)); } }
async function* arrowAsyncGeneratorWhole(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); case 1: out.push(v(5)); } }
async function* arrowAsyncGeneratorSplit(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = (x: number): number => x + 1; out.push(v(4)); yield 0; case 1: yield 0; out.push(v(5)); } }
function* recordsGeneratorWhole(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); case 1: out.push(v[1].x); } }
function* recordsGeneratorSplit(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); yield 0; case 1: yield 0; out.push(v[1].x); } }
async function recordsAsyncWhole(op: number, out: any[]): any { await 0; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); case 1: out.push(v[1].x); } }
async function recordsAsyncSplit(op: number, out: any[]): any { await 0; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); await 0; case 1: await 0; out.push(v[1].x); } }
async function* recordsAsyncGeneratorWhole(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); case 1: out.push(v[1].x); } }
async function* recordsAsyncGeneratorSplit(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = [{ x: 1 }, { x: 2 }]; out.push(v[0].x); yield 0; case 1: yield 0; out.push(v[1].x); } }
function* copiedGeneratorWhole(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = collect(3); for (let j = 0; j < v.length; j++) out.push(v[j]); case 1: out.push(v.length); } }
function* copiedGeneratorSplit(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = collect(3); for (let j = 0; j < v.length; j++) out.push(v[j]); yield 0; case 1: yield 0; out.push(v.length); } }
async function copiedAsyncWhole(op: number, out: any[]): any { await 0; switch (op) { case 0: const v = collect(3); for (let j = 0; j < v.length; j++) out.push(v[j]); case 1: out.push(v.length); } }
async function copiedAsyncSplit(op: number, out: any[]): any { await 0; switch (op) { case 0: const v = collect(3); for (let j = 0; j < v.length; j++) out.push(v[j]); await 0; case 1: await 0; out.push(v.length); } }
async function* copiedAsyncGeneratorWhole(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = collect(3); for (let j = 0; j < v.length; j++) out.push(v[j]); case 1: out.push(v.length); } }
async function* copiedAsyncGeneratorSplit(op: number, out: any[]): any { yield 0; switch (op) { case 0: const v = collect(3); for (let j = 0; j < v.length; j++) out.push(v[j]); yield 0; case 1: yield 0; out.push(v.length); } }

const bodies: [Body, number[]][] = [
  [arrowGeneratorWhole, [0, 1]],
  [arrowGeneratorSplit, [0, 1]],
  [arrowAsyncWhole, [0, 1]],
  [arrowAsyncSplit, [0, 1]],
  [arrowAsyncGeneratorWhole, [0, 1]],
  [arrowAsyncGeneratorSplit, [0, 1]],
  [recordsGeneratorWhole, [0, 1]],
  [recordsGeneratorSplit, [0, 1]],
  [recordsAsyncWhole, [0, 1]],
  [recordsAsyncSplit, [0, 1]],
  [recordsAsyncGeneratorWhole, [0, 1]],
  [recordsAsyncGeneratorSplit, [0, 1]],
  [copiedGeneratorWhole, [0, 1]],
  [copiedGeneratorSplit, [0, 1]],
  [copiedAsyncWhole, [0, 1]],
  [copiedAsyncSplit, [0, 1]],
  [copiedAsyncGeneratorWhole, [0, 1]],
  [copiedAsyncGeneratorSplit, [0, 1]],
];
async function main(): Promise<void> {
  for (const [body, ops] of bodies) for (const op of ops) {
    const out: any[] = [];
    try {
      const started = body(op, out);
      if (started[Symbol.iterator]) for (const _ of started);
      else if (started[Symbol.asyncIterator]) for await (const _ of started);
      else await started;
    } catch (e: any) { out.push(e.name + ": " + e.message); }
    console.log(body.name, op, out.join());
  }
}
main();
