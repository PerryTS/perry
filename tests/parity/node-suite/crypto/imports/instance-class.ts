// An object of a node:crypto class has the class's prototype and constructor.
import * as crypto from "node:crypto";

const classes = crypto as any;
const pem = `-----BEGIN CERTIFICATE-----
MIIBVjCB/qADAgECAhRv5Q3t9dFyVOqtItI36jZopAv4UzAKBggqhkjOPQQDAjAR
MQ8wDQYDVQQDDAZhLnRlc3QwIBcNMjYxMjIzMDEwMzUyWhgPMjEyNjExMjkwMTAz
NTJaMBExDzANBgNVBAMMBmEudGVzdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IA
BO8yNW/hFz2CzU5feRmAEnKVHbzzvkXH4g1edvCvh+K2ylQpA9LqfgtXRNt363PK
KAm8lkFW6WaYF/PFvijV4sKjMjAwMB0GA1UdDgQWBBQRqiQKUoSwamSsE6rgS3XU
1g7gRTAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0cAMEQCH1YM7OgO3k1F
tAQpZqO4vsca55sP6UluSjgfZtznvXICIQCZ7msmaKxmOImZqSkxvTfUFlpdcmFy
QcTS+kEE52QCUw==
-----END CERTIFICATE-----`;
const group = crypto.getDiffieHellman("modp5");
const prime = group.getPrime();

const objects: [string, any, any[]][] = [
  ["Sign", crypto.createSign("sha256"), ["sha256"]],
  ["Verify", crypto.createVerify("sha256"), ["sha256"]],
  ["ECDH", crypto.createECDH("prime256v1"), ["prime256v1"]],
  ["DiffieHellman", crypto.createDiffieHellman(prime, 2), [prime, 2]],
  ["DiffieHellmanGroup", group, ["modp5"]],
  ["X509Certificate", new crypto.X509Certificate(pem), [pem]],
];

for (const [name, object, args] of objects) {
  const constructor = classes[name];
  console.log(name, object.constructor.name, object.constructor === constructor);
  console.log("  instanceof", objects.map(([other]) => object instanceof classes[other]).join());
  console.log("  prototype", Object.getPrototypeOf(object) === constructor.prototype);
  console.log("  isPrototypeOf", constructor.prototype.isPrototypeOf(object));
  console.log("  in", "constructor" in object, Reflect.has(object, "constructor"), "absent" in object);
  const second = new object.constructor(...args);
  console.log("  constructed", second instanceof constructor, second.constructor === constructor);
}

const key = "constructor";
const ecdh: any = objects[2][1];
console.log("computed", ecdh[key].name, Reflect.get(ecdh, key) === classes.ECDH);
const other = new ecdh.constructor("prime256v1");
ecdh.generateKeys();
other.generateKeys();
console.log("secrets", ecdh.computeSecret(other.getPublicKey()).equals(other.computeSecret(ecdh.getPublicKey())));

ecdh.constructor = "own";
console.log("own", ecdh.constructor, ecdh instanceof classes.ECDH);
ecdh.constructor = undefined;
console.log("own undefined", ecdh.constructor, "constructor" in ecdh);

const added = crypto.createECDH("prime256v1") as any;
classes.ECDH.prototype.added = function (x: number) {
  return this === added && x;
};
console.log("added method", added.added(3));

const plain = { constructor: "plain" };
Object.setPrototypeOf(added, plain);
console.log("replaced", Object.getPrototypeOf(added) === plain, added instanceof classes.ECDH, added.constructor);
Object.setPrototypeOf(added, null);
console.log("null", Object.getPrototypeOf(added), added instanceof classes.ECDH, "constructor" in added);
