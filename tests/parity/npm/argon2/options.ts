// Every option of the npm package reaches the derivation: with a fixed salt
// the whole digest is the same text as the original's.
//
// @covers
// crates/perry-ext-argon2/src/lib.rs:
//   - js_argon2_hash
//   - js_argon2_needs_rehash
//   - js_argon2_verify
import argon2, { argon2i } from "argon2";

const salt = Buffer.from("0123456789abcdef");
const secret = Buffer.from("pepper");
const associatedData = Buffer.from("tenant-7");
const small = { memoryCost: 1024, timeCost: 2, parallelism: 1, salt };

async function failure(label: string, run: () => unknown) {
  try {
    await run();
    console.log(label, "did not fail");
  } catch (error: any) {
    console.log(label, error.name, error.message, error.code);
  }
}

async function hashes() {
  console.log("constants", argon2.argon2d, argon2.argon2i, argon2.argon2id, argon2i);
  console.log("defaults", await argon2.hash("password", { salt }));
  console.log("costs", await argon2.hash("password", small));
  console.log("lanes", await argon2.hash("password", { ...small, parallelism: 3 }));
  console.log("argon2d", await argon2.hash("password", { ...small, type: argon2.argon2d }));
  console.log("argon2i", await argon2.hash("password", { ...small, type: argon2i }));
  console.log("version", await argon2.hash("password", { ...small, version: 0x10 }));
  console.log("short", await argon2.hash("password", { ...small, hashLength: 4 }));
  console.log("long", await argon2.hash("password", { ...small, hashLength: 100 }));
  console.log("long salt", await argon2.hash("password", { ...small, salt: Buffer.alloc(80, 9) }));
  console.log("secret", await argon2.hash("password", { ...small, secret }));
  console.log("data", await argon2.hash("password", { ...small, associatedData }));
  console.log("both", await argon2.hash("password", { ...small, secret, associatedData }));
  console.log("bytes", await argon2.hash(Buffer.from([0, 255, 128]), small));
  console.log("empty", await argon2.hash("", small));
  const raw: any = await argon2.hash("password", { ...small, raw: true });
  console.log("raw", Buffer.isBuffer(raw), raw.toString("hex"));
}

async function digests() {
  // Made by argon2 0.45.3 in Node.
  const plain =
    "$argon2id$v=19$m=1024,t=2,p=2$AQEBAQEBAQEBAQEBAQEBAQ$w6smBXmqct1sBrwX4pO6/U3ykTPE3Ysi4OO3slj0p9w";
  const peppered =
    "$argon2id$v=19$m=1024,t=2,p=2$AQEBAQEBAQEBAQEBAQEBAQ$9CQDOfDDuoquDs5Z2NZQFMAegl73DPK2SYqe588XrYA";
  console.log("plain", await argon2.verify(plain, "x"), await argon2.verify(plain, "y"));
  console.log("no secret", await argon2.verify(peppered, "x"));
  console.log("wrong secret", await argon2.verify(peppered, "x", { secret }));
  console.log("secret", await argon2.verify(peppered, "x", { secret: Buffer.from("s") }));

  const random = await argon2.hash("password", { ...small, salt: undefined, secret, associatedData });
  console.log("random salt", random.split("$")[4].length);
  console.log("own", await argon2.verify(random, "password", { secret }));
  console.log("own, no secret", await argon2.verify(random, "password"));
  const old = await argon2.hash("password", { ...small, version: 0x10, type: argon2.argon2d });
  console.log("old", await argon2.verify(old, "password"));
  console.log("no version", await argon2.verify(old.replace("$v=16", ""), "password"));
  console.log("other id", await argon2.verify("$scrypt$ln=1$c2FsdA$aGFzaA", "password"));
  const bcrypt = "$2b$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy";
  console.log("bcrypt", await argon2.verify(bcrypt, "password"));
}

async function rehash() {
  const digest = await argon2.hash("password", small);
  const same = { memoryCost: 1024, timeCost: 2, parallelism: 1 };
  console.log("defaults", argon2.needsRehash(digest));
  console.log("same", argon2.needsRehash(digest, same));
  console.log("memory", argon2.needsRehash(digest, { ...same, memoryCost: 2048 }));
  console.log("time", argon2.needsRehash(digest, { ...same, timeCost: 3 }));
  console.log("lanes", argon2.needsRehash(digest, { ...same, parallelism: 4 }));
  console.log("version", argon2.needsRehash(digest, { ...same, version: 0x10 }));
  console.log("fresh", argon2.needsRehash(await argon2.hash("password")));
}

async function failures() {
  const hash = (options: any) => () => argon2.hash("password", { ...small, ...options });
  await failure("hashLength max", hash({ hashLength: 2 ** 32 }));
  await failure("memoryCost max", hash({ memoryCost: 2 ** 32 }));
  await failure("timeCost max", hash({ timeCost: 2 ** 32 }));
  await failure("parallelism max", hash({ parallelism: 2 ** 24 }));
  await failure("hashLength min", hash({ hashLength: 3 }));
  await failure("memoryCost min", hash({ memoryCost: 7 }));
  await failure("memoryCost lanes", hash({ memoryCost: 31, parallelism: 4 }));
  await failure("timeCost min", hash({ timeCost: 0 }));
  await failure("parallelism min", hash({ parallelism: 0 }));
  await failure("salt min", hash({ salt: Buffer.alloc(7) }));
  await failure("type", hash({ type: 3 }));
  await failure("empty digest", () => argon2.verify("", "password"));
  await failure("no digest", () => argon2.verify("password", "password"));
  await failure("many fields", () => argon2.verify("$argon2id$v=19$m=8,t=1,p=1$a$b$c", "password"));
  await failure("bad id", () => argon2.verify("$Argon$v=19$m=8,t=1,p=1$a$b", "password"));
  await failure("bad params", () => argon2.verify("$argon2id$v=19$m,t=1,p=1$a$b", "password"));
  await failure("rehash", () => argon2.needsRehash("password"));
}

await hashes();
await digests();
await rehash();
await failures();
