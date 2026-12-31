// The npm original with its own addon: every kind of hash, its errors, and many at once.
import argon2 from "argon2";
const salt = Buffer.alloc(16, 3),
  base = { salt, timeCost: 2, memoryCost: 1024, parallelism: 1 };
for (const type of [argon2.argon2d, argon2.argon2i, argon2.argon2id])
  console.log(await argon2.hash("pw", { ...base, type }));
console.log(
  await argon2.hash(Buffer.from("pÿ€"), {
    ...base,
    hashLength: 64,
    associatedData: Buffer.from("ad"),
    secret: Buffer.from("s"),
  }),
);
const s = await argon2.hash("pw", { ...base, secret: Buffer.from("s") });
console.log(
  await argon2.verify(s, "pw", { secret: Buffer.from("s") }),
  await argon2.verify(s, "pw", { secret: Buffer.from("t") }),
);
for (const bad of [{ timeCost: 0 }, { parallelism: 0 }, { hashLength: 1 }, { salt: Buffer.alloc(2) }])
  try {
    await argon2.hash("pw", { ...base, ...bad });
    console.log("no error");
  } catch (e) {
    console.log(e.name, e.code, e.message);
  }
try {
  await argon2.verify("garbage", "pw");
} catch (e) {
  console.log(e.name, e.message);
}
const hs = await Promise.all(
  Array.from({ length: 100 }, (_, i) => argon2.hash("p" + i, { ...base, memoryCost: 64 })),
);
console.log(new Set(hs).size, hs[99]);
let ok = 0;
for (let i = 0; i < 100; i++) ok += await argon2.verify(hs[i], "p" + i);
console.log(ok);
