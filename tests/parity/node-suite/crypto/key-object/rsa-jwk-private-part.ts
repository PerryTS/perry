// An RSA JWK with a `d` has a whole private part that belongs to its `n`, also
// when only the public key is made of it.
import { createPrivateKey, createPublicKey, generateKeyPairSync } from "node:crypto";

const jwkOf = (): any => generateKeyPairSync("rsa", { modulusLength: 1024 }).privateKey.export({ format: "jwk" });
const own = jwkOf();
const other = jwkOf();
const standard = (text: string) => Buffer.from(text, "base64url").toString("base64");
const make = (create: any, key: any) => {
  try {
    return create({ key, format: "jwk" }).type;
  } catch (error: any) {
    return `${error.name} ${error.code} ${error.message}`;
  }
};
const show = (name: string, changes: any) => {
  const key = { ...own, ...changes };
  console.log(name, "|", make(createPublicKey, key), "|", make(createPrivateKey, key));
};

show("same key", {});
show("primes swapped", { p: own.q, q: own.p, dp: own.dq, dq: own.dp });
show("n of another key", { n: other.n });
show("n of another key, standard base64", { n: standard(other.n) });
show("no d", { d: undefined });
show("no private part", { d: undefined, p: undefined, q: undefined, dp: undefined, dq: undefined, qi: undefined });
show("oth", { oth: [] });
for (const member of ["p", "q"]) {
  show(`${member} of another key`, { [member]: other[member] });
  show(`${member} empty`, { [member]: "" });
  show(`${member} cut short`, { [member]: own[member].slice(0, -4) });
}
for (const member of ["p", "q", "dp", "dq", "qi"]) {
  show(`no ${member}`, { [member]: undefined });
  show(`${member} null`, { [member]: null });
  show(`${member} number`, { [member]: 3 });
}

// A part longer than `n` is refused; node names that error otherwise.
for (const member of ["d", "dp", "dq", "qi"]) {
  const key = { ...own, [member]: Buffer.alloc(129, 255).toString("base64url") };
  console.log(member, "too long", make(createPublicKey, key) === "public", make(createPrivateKey, key) === "private");
}
