// perry-test: run-timeout=180
// Sixty sequential hashes keep pending promises across allocation pressure.
// The Node oracle also pays the full default cost of each hash.

import argon2 from "argon2";

async function inner(pw: string): Promise<string> {
  const h = await argon2.hash(pw);
  return h;
}

function pressure(): string[] {
  // Push enough allocation through the nursery to force at least one
  // GC cycle per iteration on the default 64 MB initial threshold.
  const out: string[] = [];
  for (let i = 0; i < 30000; i++) {
    out.push("pressure-block-" + i + "-xxxxxxxxxxxxxxxxxxxxxx");
  }
  return out;
}

async function handler(i: number): Promise<number> {
  const a = await inner("pw-a-" + i);
  // Sanity check: hash must be a valid argon2id string. Pre-fix, GC
  // could swap the string out from under us if the hash pointer landed
  // in a reclaimed block.
  if (!a.startsWith("$argon2id$")) {
    throw new Error("iter " + i + " corrupted hash a: " + a);
  }
  const big1 = pressure();
  const b = await inner("pw-b-" + i);
  if (!b.startsWith("$argon2id$")) {
    throw new Error("iter " + i + " corrupted hash b: " + b);
  }
  const big2 = pressure();
  const c = await inner("pw-c-" + i);
  if (!c.startsWith("$argon2id$")) {
    throw new Error("iter " + i + " corrupted hash c: " + c);
  }
  return a.length + b.length + c.length + big1.length + big2.length;
}

async function main() {
  let total = 0;
  for (let i = 0; i < 20; i++) {
    total += await handler(i);
  }
  console.log("iterations completed without crash or hash corruption");
}

await main();
console.log("issue 859 regression: ok");
