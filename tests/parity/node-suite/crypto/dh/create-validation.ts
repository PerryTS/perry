import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

// The RFC 3526 1536-bit MODP prime.
const hex =
  "ffffffffffffffffc90fdaa22168c234c4c6628b80dc1cd129024e088a67cc74020bbea63b139b22514a08798e3404dd" +
  "ef9519b3cd3a431b302b0a6df25f14374fe1356d6d51c245e485b576625e7ec6f44c42e9a637ed6b0bff5cb6f406b7ed" +
  "ee386bfb5a899fa5ae9f24117c4b1fe649286651ece45b3dc2007cb8a163bf0598da48361c55d39a69163fa8fd24cf5f" +
  "83655d23dca3ad961c62f356208552bb9ed529077096966d670c354e4abc9804f1746c08ca237327ffffffffffffffff";
const prime = Buffer.from(hex, "hex");

function attempt(label: string, ...args: any[]) {
  for (const create of [
    () => (crypto as any).createDiffieHellman(...args),
    () => new (crypto as any).DiffieHellman(...args),
  ]) {
    try {
      const dh = create();
      console.log(label, "ok", dh.getPrime().length, dh.getGenerator("hex"));
    } catch (error: any) {
      console.log(label, error.name, error.code, error.message);
    }
  }
}

attempt("no arguments");
for (const size of [undefined, null, true, {}, [], Symbol("s"), 1.5, NaN, Infinity, 2 ** 31, -1, 0, 1, 2, 511, "", Buffer.alloc(0), Buffer.from([0])]) {
  attempt(`size ${typeof size} ${String(size)}`, size);
}
for (const generator of [0, null, false, "", undefined, NaN, 2, 5, 1, -1, 1.5, 2 ** 40, true, {}, [], Buffer.alloc(0), Buffer.from([0, 1]), Buffer.from([5]), "\x02"]) {
  attempt(`generator ${typeof generator} ${String(generator)}`, prime, generator);
}
attempt("encoded", hex, "hex");
attempt("encoded upper", hex, "HEX", 5);
attempt("encoded generator", hex, "hex", "05", "hex");
attempt("base64 generator", hex, "hex", "BQ==", "base64");
attempt("default generator encoding", hex, "hex", "\x05");
attempt("generator second", prime, "05", "hex");
attempt("generator after undefined", prime, undefined, 5);
attempt("zero generator", hex, "hex", "00", "hex");
attempt("unknown generator encoding", hex, "hex", "05", "nope");
attempt("base64url prime", prime.toString("base64url"), "base64url");
attempt("latin1 prime", prime.toString("latin1"), "latin1");
attempt("array buffer", prime.buffer.slice(prime.byteOffset, prime.byteOffset + prime.length));
attempt("size generator 1", 512, 1);
attempt("size string generator", 512, "02", "hex");
attempt("small size before generator", 1, 1);
