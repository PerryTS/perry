// The parts of a PKCS#12 file have OpenSSL's limit on the iteration count, and
// its outer content is plain. The program runs itself as a child with a time limit.
import { spawnSync } from "node:child_process";
import { createHash, createCipheriv } from "node:crypto";
import * as tls from "node:tls";

const passphrase = "s";

function der(tag: number, ...parts: Uint8Array[]): Buffer {
  const body = Buffer.concat(parts);
  const n = body.length;
  const length = n < 128 ? [n] : n < 256 ? [0x81, n] : [0x82, n >> 8, n & 255];
  return Buffer.concat([Buffer.from([tag, ...length]), body]);
}
const hex = (text: string) => Buffer.from(text, "hex");
const encryptedDataOid = hex("06092a864886f70d010706");
const dataOid = hex("06092a864886f70d010701");
const tripleDes = hex("060a2a864886f70d010c0103");
const salt = Buffer.alloc(8, 1);

// PKCS#12 key derivation (RFC 7292, appendix B) with one iteration.
function derive(id: number, size: number): Buffer {
  const password = Buffer.from([0, passphrase.charCodeAt(0), 0, 0]);
  const fill = (bytes: Buffer) => Buffer.alloc(64, bytes);
  const input = Buffer.concat([fill(salt), fill(password)]);
  const out: Buffer[] = [];
  for (let have = 0; have < size; have += 20) {
    const a = createHash("sha1").update(Buffer.alloc(64, id)).update(input).digest();
    out.push(a);
    const b = Buffer.alloc(64, a);
    for (let at = 0; at < input.length; at += 64) {
      let carry = 1;
      for (let i = 63; i >= 0; i--) {
        carry += input[at + i] + b[i];
        input[at + i] = carry & 255;
        carry >>= 8;
      }
    }
  }
  return Buffer.concat(out).subarray(0, size);
}

function encryptedData(iterations: Buffer, content: Buffer): Buffer {
  const algorithm = der(0x30, tripleDes, der(0x30, der(4, salt), der(2, iterations)));
  const info = der(0x30, dataOid, algorithm, der(0x80, content));
  return der(0x30, encryptedDataOid, der(0xa0, der(0x30, hex("020100"), info)));
}

function pfx(nested: boolean): Buffer {
  // 2 ** 40 iterations; OpenSSL reads the number as an int.
  const inner = der(0x30, encryptedData(hex("010000000000"), Buffer.alloc(16)));
  let content: Buffer;
  if (nested) {
    const cipher = createCipheriv("des-ede3-cbc", derive(1, 24), derive(2, 8));
    content = encryptedData(hex("01"), Buffer.concat([cipher.update(inner), cipher.final()]));
  } else {
    content = der(0x30, dataOid, der(0xa0, der(4, inner)));
  }
  return der(0x30, hex("020103"), content);
}

const kind = process.env.PFX_KIND;
if (kind) {
  try {
    tls.createServer({ pfx: pfx(kind === "nested"), passphrase });
    console.log("accepted");
  } catch {
    console.log("refused");
  }
} else {
  for (const PFX_KIND of ["plain", "nested"]) {
    const child = spawnSync(process.execPath, process.argv.slice(1), {
      env: { ...process.env, PFX_KIND },
      encoding: "utf8",
      timeout: 8000,
      killSignal: "SIGKILL",
    });
    console.log(PFX_KIND, child.signal ? "timed out" : child.stdout.trim());
  }
}
