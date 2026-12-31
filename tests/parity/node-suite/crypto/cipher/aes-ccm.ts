import * as crypto from "node:crypto";

const hex = (s: string) => Buffer.from(s, "hex");
const attempt = (label: string, run: () => unknown) => {
  try {
    const v = run();
    console.log(label, Buffer.isBuffer(v) ? `<${v.toString("hex")}>` : typeof v);
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
};
const seal = (key: Buffer, nonce: Buffer, plain: Buffer | string, tagLength = 16, aad?: Buffer) => {
  const c = crypto.createCipheriv(`aes-${key.length * 8}-ccm` as any, key, nonce, { authTagLength: tagLength }) as any;
  if (aad) c.setAAD(aad, { plaintextLength: Buffer.byteLength(plain) });
  const text = Buffer.concat([c.update(plain), c.final()]);
  return { text, tag: c.getAuthTag() as Buffer };
};

// NIST SP 800-38C, appendix C, examples 1 to 4.
const key = hex("404142434445464748494a4b4c4d4e4f");
const range = (from: number, n: number) => Buffer.from(Array.from({ length: n }, (_, i) => (from + i) & 255));
for (const [nonce, aad, plain, tagLength, expected] of [
  [range(0x10, 7), range(0, 8), range(0x20, 4), 4, "7162015b4dac255d"],
  [range(0x10, 8), range(0, 16), range(0x20, 16), 6, "d2a1f0e051ea5f62081a7792073d593d1fc64fbfaccd"],
  [range(0x10, 12), range(0, 20), range(0x20, 24), 8, "e3b201a9f5b71a7a9b1ceaeccd97e70b6176aad9a4428aa5484392fbc1b09951"],
  [range(0x10, 13), Buffer.concat(Array(256).fill(range(0, 256))), range(0x20, 32), 14,
    "69915dad1e84c6376a68c2967e4dab615ae0fd1faec44cc484828529463ccf72b4ac6bec93e8598e7f0dadbcea5b"],
] as [Buffer, Buffer, Buffer, number, string][]) {
  const { text, tag } = seal(key, nonce, plain, tagLength, aad);
  const got = text.toString("hex") + tag.toString("hex");
  console.log(got, got === expected);
}

const k = Buffer.alloc(16, 1);
const n = Buffer.alloc(12, 2);
for (const size of [16, 24, 32]) {
  for (const length of [0, 1, 15, 16, 17, 31, 32, 33, 100]) {
    const plain = Buffer.alloc(length, 0x41);
    const aad = Buffer.alloc(length, 7);
    const { text, tag } = seal(Buffer.alloc(size, 3), n, plain, 16, aad);
    const d = crypto.createDecipheriv(`aes-${size * 8}-ccm` as any, Buffer.alloc(size, 3), n, { authTagLength: 16 }) as any;
    d.setAuthTag(tag).setAAD(aad, { plaintextLength: length });
    const opened = d.update(text);
    d.final();
    console.log(size, length, text.toString("hex").slice(0, 40), tag.toString("hex"), opened.equals(plain));
  }
}
// The length of the additional data has three forms.
for (const length of [0xfeff, 0xff00, 70000]) {
  console.log("aad", length, seal(k, n, "hello", 16, Buffer.alloc(length, 5)).tag.toString("hex"));
}

const make = (o: any = { authTagLength: 16 }) => crypto.createCipheriv("aes-128-ccm", k, n, o) as any;
const open = (o: any = { authTagLength: 16 }) => crypto.createDecipheriv("aes-128-ccm", k, n, o) as any;

attempt("no options", () => make(undefined as any) && crypto.createCipheriv("aes-128-ccm" as any, k, n));
attempt("no tag length", () => make({}));
attempt("no tag length, alias", () => crypto.createCipheriv("ID-aes128-CCM" as any, k, n));
attempt("no tag length, decipher", () => open({}));
for (const length of [0, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17]) {
  attempt(`tag length ${length}`, () => make({ authTagLength: length }));
  attempt(`tag length ${length}, decipher`, () => open({ authTagLength: length }));
}
for (const length of [0, 6, 7, 10, 13, 14, 16]) {
  attempt(`nonce ${length}`, () => crypto.createCipheriv("aes-128-ccm", k, Buffer.alloc(length), { authTagLength: 16 }));
}
attempt("null nonce", () => crypto.createCipheriv("aes-128-ccm", k, null as any, { authTagLength: 16 }));
attempt("nonce before tag length", () => crypto.createCipheriv("aes-128-ccm" as any, k, Buffer.alloc(3)));
attempt("tag length before key", () => crypto.createCipheriv("aes-128-ccm" as any, Buffer.alloc(3), n));
attempt("key length", () => crypto.createCipheriv("aes-128-ccm", Buffer.alloc(3), n, { authTagLength: 16 }));

const run = (label: string, c: any, ...steps: [string, ...any[]][]) => {
  for (const [method, ...args] of steps) attempt(`${label}: ${method}`, () => c[method](...args));
};
const five = { plaintextLength: 5 };
const aad = Buffer.from("aad");
const { text, tag } = seal(k, n, "hello");
const withAad = seal(k, n, "hello", 16, aad);
const empty = seal(k, n, "");
const wrong = Buffer.from(tag);
wrong[15] ^= 1;

run("one update", make(), ["getAuthTag"], ["update", "hello"], ["getAuthTag"], ["final"], ["getAuthTag"], ["final"], ["update", "x"]);
run("two updates", make(), ["update", "hello"], ["update", "again"], ["final"], ["getAuthTag"], ["final"]);
run("empty update first", make(), ["update", ""], ["update", "hello"], ["final"]);
// No getAuthTag here: OpenSSL's tag no longer opens the message, Perry's does.
run("empty update last", make(), ["update", "hello"], ["update", ""], ["update", Buffer.alloc(0)], ["final"], ["final"]);
run("empty update last, aad", make(), ["setAAD", aad, five], ["update", "hello"], ["update", ""], ["final"]);
run("empty update after a rejected one", make(), ["update", "hello"], ["update", "x"], ["update", ""], ["final"]);
run("empty updates only", make(), ["update", ""], ["update", ""], ["final"], ["getAuthTag"]);
run("final only", make(), ["final"], ["getAuthTag"]);
run("aad without length", make(), ["setAAD", aad], ["setAAD", aad, {}], ["update", "hello"], ["final"], ["getAuthTag"]);
run("bad length", make(), ["setAAD", aad, { plaintextLength: -1 }], ["setAAD", aad, { plaintextLength: "5" }]);
run("aad", make(), ["setAAD", aad, five], ["update", "hello"], ["final"], ["getAuthTag"]);
run("the last aad counts", make(), ["setAAD", Buffer.from("other"), five], ["setAAD", aad, five], ["update", "hello"], ["final"], ["getAuthTag"]);
run("an empty aad replaces", make(), ["setAAD", aad, five], ["setAAD", "", five], ["update", "hello"], ["final"], ["getAuthTag"]);
run("another length", make(), ["setAAD", aad, { plaintextLength: 4 }], ["update", "hello"], ["update", "hell"], ["final"], ["getAuthTag"]);
run("length without update", make(), ["setAAD", aad, five], ["final"], ["getAuthTag"]);
run("aad only", make(), ["setAAD", aad, { plaintextLength: 0 }], ["final"], ["getAuthTag"]);

run("good", open(), ["setAuthTag", tag], ["update", text], ["final"], ["final"], ["update", text]);
run("good, then more", open(), ["setAuthTag", tag], ["update", text], ["update", text], ["final"]);
run("wrong tag", open(), ["setAuthTag", wrong], ["update", text], ["update", text], ["final"], ["final"]);
run("wrong tag, text", open(), ["setAuthTag", wrong], ["update", text, undefined, "utf8"], ["final", "utf8"]);
run("no tag", open(), ["update", text], ["setAuthTag", tag], ["final"]);
run("split", open(), ["setAuthTag", tag], ["update", text.subarray(0, 2)], ["update", text.subarray(2)], ["final"]);
run("changed text", open(), ["setAuthTag", tag], ["update", Buffer.from("hello")], ["final"]);
run("tag length", open(), ["setAuthTag", tag.subarray(0, 8)], ["setAuthTag", tag], ["setAuthTag", tag]);
run("tag then aad", open(), ["setAuthTag", withAad.tag], ["setAAD", aad, five], ["update", withAad.text], ["final"]);
run("aad then tag", open(), ["setAAD", aad, five], ["setAuthTag", withAad.tag], ["update", withAad.text], ["final"]);
run("aad missing", open(), ["setAuthTag", withAad.tag], ["update", withAad.text], ["final"]);
run("aad changed", open(), ["setAuthTag", withAad.tag], ["setAAD", "AAD", five], ["update", withAad.text], ["final"]);
run("aad, another length", open(), ["setAuthTag", withAad.tag], ["setAAD", aad, { plaintextLength: 4 }], ["update", withAad.text], ["final"]);
run("aad without length", open(), ["setAAD", aad]);
run("empty", open(), ["setAuthTag", empty.tag], ["update", ""], ["final"]);
run("empty, wrong tag", open(), ["setAuthTag", tag], ["update", ""], ["final"]);
run("empty without update", open(), ["setAuthTag", empty.tag], ["final"]);

// The nonce leaves 15 - n bytes for the length of the message.
const long = crypto.createCipheriv("aes-128-ccm", k, Buffer.alloc(13, 2), { authTagLength: 16 }) as any;
attempt("65536 announced", () => long.setAAD(aad, { plaintextLength: 65536 }));
attempt("65536", () => long.update(Buffer.alloc(65536)));
attempt("65535", () => crypto.createHash("sha256").update(long.update(Buffer.alloc(65535))).digest());
attempt("65535", () => long.final());
attempt("65535", () => long.getAuthTag());

const stream = make();
const out: Buffer[] = [];
stream.on("data", (b: Buffer) => out.push(b));
stream.on("end", () => console.log("stream", Buffer.concat(out).equals(text), stream.getAuthTag().equals(tag)));
stream.end("hello");

const parts = make();
const received: Buffer[] = [];
parts.on("error", (e: Error) => console.log("stream with an empty write", e.message));
parts.on("data", (b: Buffer) => received.push(b));
parts.on("end", () => console.log("stream with an empty write", Buffer.concat(received).equals(text)));
parts.write("hello");
parts.write(Buffer.alloc(0));
parts.end();
