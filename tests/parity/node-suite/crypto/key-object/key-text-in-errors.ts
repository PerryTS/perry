// A KeyObject given where a name, an encoding or an option belongs: the error
// names its class and never contains the key.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";
import * as fs from "node:fs";
import * as dns from "node:dns";
import { Readable, Writable } from "node:stream";
import { StringDecoder } from "node:string_decoder";

const api: any = crypto;
const anyFs: any = fs;
const ed = crypto.generateKeyPairSync("ed25519").privateKey;
const pair = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const ec = pair.privateKey;
const b = Buffer.alloc(16);
const dh = crypto.createECDH("prime256v1");
dh.generateKeys();
const d0 = crypto.getDiffieHellman("modp14");
d0.generateKeys();

// Perry reports these exactly as Node does.
const same: Record<string, (k: any) => unknown> = {
  secretEnc: (k) => api.createSecretKey("ab", k),
  signAlg: (k) => api.sign(k, b, ed),
  verifyAlg: (k) => api.verify(k, b, ed, b),
  createSign: (k) => api.createSign(k),
  createHmac: (k) => api.createHmac(k, "a"),
  digest: (k) => api.createHash("sha256").digest(k),
  hmacDigest: (k) => api.createHmac("sha256", "a").digest(k),
  cipher: (k) => api.createCipheriv(k, b, b),
  cipherUp: (k) => api.createCipheriv("aes-128-cbc", b, b).update("a", k),
  cipherUpOut: (k) => api.createCipheriv("aes-128-cbc", b, b).update("a", "utf8", k),
  cipherFinal: (k) => api.createCipheriv("aes-128-cbc", b, b).final(k),
  signOut: (k) => api.createSign("sha256").update("a").sign(ec, k),
  signUp: (k) => api.createSign("sha256").update("a", k),
  verifyEnc: (k) => api.createVerify("sha256").verify(ec, "aa", k),
  context: (k) => api.sign(null, b, { key: ed, context: k }),
  derType: (k) => api.createPrivateKey({ key: b, format: "der", type: k }),
  exportFormat: (k) => ec.export({ format: k, type: "pkcs8" }),
  exportType: (k) => ec.export({ format: "pem", type: k }),
  ecdhCurve: (k) => api.createECDH(k),
  ecdhKeys: (k) => dh.generateKeys(k),
  ecdhFormat: (k) => dh.getPublicKey("hex", k),
  ecdhPriv: (k) => dh.getPrivateKey(k),
  ecdhSecretEnc: (k) => dh.computeSecret("aa", k),
  convert: (k) => api.ECDH.convertKey("aa", k),
  convertEnc: (k) => api.ECDH.convertKey("aa", "prime256v1", k),
  convertOut: (k) => api.ECDH.convertKey(dh.getPublicKey(), "prime256v1", undefined, k),
  convertFmt: (k) => api.ECDH.convertKey(dh.getPublicKey(), "prime256v1", undefined, "hex", k),
  dhOut: (k) => d0.getPrime(k),
  genKind: (k) => api.generateKeyPairSync(k),
  genLen: (k) => api.generateKeyPairSync("rsa", { modulusLength: k }),
  genCurve: (k) => api.generateKeyPairSync("ec", { namedCurve: k }),
  genEncT: (k) => api.generateKeyPairSync("ec", { namedCurve: "P-256", privateKeyEncoding: { type: k, format: "pem" } }),
  genEncF: (k) => api.generateKeyPairSync("ec", { namedCurve: "P-256", privateKeyEncoding: { type: "pkcs8", format: k } }),
  pbkdf2: (k) => api.pbkdf2Sync("a", "b", 1, 8, k),
  pbkdf2It: (k) => api.pbkdf2Sync("a", "b", k, 8, "sha1"),
  scrypt: (k) => api.scryptSync("a", "b", 8, k),
  scryptN: (k) => api.scryptSync("a", "b", 8, { N: k }),
  scryptLen: (k) => api.scryptSync("a", "b", k),
  argon: (k) => api.argon2Sync(k, {}),
  randomBytes: (k) => api.randomBytes(k),
  bufEnc: (k) => Buffer.from("a", k),
  bufLen: (k) => Buffer.alloc(k),
  bufToString: (k) => b.toString(k),
  bufAt: (k) => (b as any).readInt8(k),
  textDecoder: (k) => new TextDecoder(k),
  readFile: (k) => anyFs.readFileSync("/", { encoding: k }),
  readFilePath: (k) => fs.readFileSync(k),
  kill: (k) => process.kill(process.pid, k),
  umask: (k) => process.umask(k),
  resultOrder: (k) => dns.setDefaultResultOrder(k),
};
// These differ from Node in another way; only the key matters here.
const quiet: Record<string, (k: any) => unknown> = {
  createHash: (k) => api.createHash(k),
  hash: (k) => api.hash(k, "a"),
  cipherIv: (k) => api.createCipheriv("aes-128-cbc", b, k),
  cipherKey: (k) => api.createCipheriv("aes-128-cbc", k, b),
  jwkKty: (k) => api.createPublicKey({ key: { kty: k }, format: "jwk" }),
  jwkKey: (k) => api.createPublicKey({ key: k, format: "jwk" }),
  exportCipher: (k) => ec.export({ format: "pem", type: "pkcs8", cipher: k, passphrase: "a" }),
  exportPass: (k) => ec.export({ format: "pem", type: "pkcs8", cipher: "aes-256-cbc", passphrase: k }),
  exportOpt: (k) => ec.export(k),
  dsaEnc: (k) => api.sign("sha256", b, { key: ec, dsaEncoding: k }),
  passphrase: (k) => api.createPrivateKey({ key: "a", passphrase: k }),
  ecdhSecret: (k) => dh.computeSecret(k),
  dhGroup: (k) => api.getDiffieHellman(k),
  dhGen: (k) => api.createDiffieHellman(b, k),
  dhStateless: (k) => api.diffieHellman(k),
  genOpt: (k) => api.generateKeyPairSync("rsa", k),
  genEnc: (k) => api.generateKeyPairSync("ec", { namedCurve: "P-256", privateKeyEncoding: k }),
  genEncC: (k) => api.generateKeyPairSync("ec", { namedCurve: "P-256", privateKeyEncoding: { type: "pkcs8", format: "pem", cipher: k, passphrase: "a" } }),
  argonOpt: (k) => api.argon2Sync("argon2id", { message: "a", nonce: b, parallelism: k, tagLength: 8, memory: 64, passes: 1 }),
  randomInt: (k) => api.randomInt(k),
  randomFill: (k) => api.randomFillSync(k),
  uuid: (k) => api.randomUUID(k),
  decap: (k) => api.decapsulate(ed, k),
  x509: (k) => new api.X509Certificate(k),
  stringDecoder: (k) => new StringDecoder(k),
  setEncoding: (k) => new Readable({ read() {} }).setEncoding(k),
  setDefaultEncoding: (k) => new Writable({ write() {} }).setDefaultEncoding(k),
  readStream: (k) => fs.createReadStream(import.meta.filename, { encoding: k }).destroy(),
  readdir: (k) => anyFs.readdirSync("/", { encoding: k }),
};

const secret = "A SECRET KEY";
const keys: [string, any, string[]][] = [
  ["private", ec, ["PRIVATE KEY", "PERRY-", (ec.export({ format: "jwk" }) as any).d.slice(0, 8), (ec.export({ format: "pem", type: "pkcs8" }) as string).slice(60, 70)]],
  ["ed25519", ed, ["PRIVATE KEY", "PERRY-", (ed.export({ format: "jwk" }) as any).d.slice(0, 8)]],
  ["public", pair.publicKey, ["PUBLIC KEY", (pair.publicKey.export({ format: "jwk" }) as any).x.slice(0, 8)]],
  ["secret", crypto.createSecretKey(Buffer.from(secret)), [secret, Buffer.from(secret).toString("base64")]],
];
for (const [kind, key, texts] of keys) {
  for (const [printed, uses] of [[kind === "private", same], [false, same], [false, quiet]] as const) {
    for (const [name, use] of Object.entries(uses)) {
      let error: any;
      try {
        use(key);
      } catch (thrown) {
        error = thrown;
      }
      if (printed) console.log(name, error?.code, error?.message);
      const text = String(error?.message) + String(error?.stack);
      if (texts.some((part) => text.includes(part))) console.log("key text in the error of", kind, name);
    }
  }
}
