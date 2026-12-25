// The `this` of a native completion callback: undefined where Node calls the
// callback from JS, an object where it calls it on its request object (#17706).
// One function per API: the compiler folds a test of `this` where it knows it.
import * as crypto from "node:crypto";
import * as dns from "node:dns";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-17706-"));
const file = path.join(dir, "file");
fs.writeFileSync(file, "abc");
const fd = fs.openSync(file, "r+");
const key = Buffer.alloc(16);

await new Promise<void>((done) => {
  fs.stat("/", function (this: any) {
    const self = this;
    console.log("fs.stat", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.stat(path.join(dir, "none"), function (this: any) {
    const self = this;
    console.log("fs.stat error", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.lstat("/", function (this: any) {
    const self = this;
    console.log("fs.lstat", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.fstat(fd, function (this: any) {
    const self = this;
    console.log("fs.fstat", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.access(file, function (this: any) {
    const self = this;
    console.log("fs.access", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.exists(file, function (this: any) {
    const self = this;
    console.log("fs.exists", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.readdir(dir, function (this: any) {
    const self = this;
    console.log("fs.readdir", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.open(path.join(dir, "none"), "r", function (this: any) {
    const self = this;
    console.log("fs.open", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.read(fd, Buffer.alloc(2), 0, 2, 0, function (this: any) {
    const self = this;
    console.log("fs.read", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.write(fd, "x", function (this: any) {
    const self = this;
    console.log("fs.write", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.mkdir(path.join(dir, "sub"), function (this: any) {
    const self = this;
    console.log("fs.mkdir", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.copyFile(file, path.join(dir, "copy"), function (this: any) {
    const self = this;
    console.log("fs.copyFile", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.unlink(path.join(dir, "copy"), function (this: any) {
    const self = this;
    console.log("fs.unlink", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.readFile(file, function (this: any) {
    const self = this;
    console.log("fs.readFile", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.readFile(path.join(dir, "none"), function (this: any) {
    const self = this;
    console.log("fs.readFile error", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.writeFile(path.join(dir, "w"), "x", function (this: any) {
    const self = this;
    console.log("fs.writeFile", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.writeFile(path.join(dir, "none", "w"), "x", function (this: any) {
    const self = this;
    console.log("fs.writeFile error", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  fs.appendFile(path.join(dir, "w"), "x", function (this: any) {
    const self = this;
    console.log("fs.appendFile", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.generatePrime(32, {}, function (this: any) {
    const self = this;
    console.log("crypto.generatePrime", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.randomInt(0, 5, function (this: any) {
    const self = this;
    console.log("crypto.randomInt", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.checkPrime(7n, function (this: any) {
    const self = this;
    console.log("crypto.checkPrime", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.randomBytes(4, function (this: any) {
    const self = this;
    console.log("crypto.randomBytes", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.pbkdf2("a", "b", 1, 8, "sha256", function (this: any) {
    const self = this;
    console.log("crypto.pbkdf2", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.scrypt("a", "b", 8, { N: 16 }, function (this: any) {
    const self = this;
    console.log("crypto.scrypt", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.hkdf("sha256", key, "b", "c", 8, function (this: any) {
    const self = this;
    console.log("crypto.hkdf", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  crypto.generateKey("hmac", { length: 64 }, function (this: any) {
    const self = this;
    console.log("crypto.generateKey", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  dns.lookup("127.0.0.1", function (this: any) {
    const self = this;
    console.log("dns.lookup address", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
await new Promise<void>((done) => {
  dns.lookup("localhost", function (this: any) {
    const self = this;
    console.log("dns.lookup name", self === undefined ? "undefined" : typeof self, self ? "yes" : "no");
    done();
  });
});
fs.closeSync(fd);
fs.rmSync(dir, { recursive: true });
