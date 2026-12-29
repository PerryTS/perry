// A getter a program adds to X509Certificate.prototype is read before the arguments run.
import * as crypto from "node:crypto";

const certificate: any = new crypto.X509Certificate(`-----BEGIN CERTIFICATE-----
MIIBVjCB/qADAgECAhRv5Q3t9dFyVOqtItI36jZopAv4UzAKBggqhkjOPQQDAjAR
MQ8wDQYDVQQDDAZhLnRlc3QwIBcNMjYxMjIzMDEwMzUyWhgPMjEyNjExMjkwMTAz
NTJaMBExDzANBgNVBAMMBmEudGVzdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IA
BO8yNW/hFz2CzU5feRmAEnKVHbzzvkXH4g1edvCvh+K2ylQpA9LqfgtXRNt363PK
KAm8lkFW6WaYF/PFvijV4sKjMjAwMB0GA1UdDgQWBBQRqiQKUoSwamSsE6rgS3XU
1g7gRTAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0cAMEQCH1YM7OgO3k1F
tAQpZqO4vsca55sP6UluSjgfZtznvXICIQCZ7msmaKxmOImZqSkxvTfUFlpdcmFy
QcTS+kEE52QCUw==
-----END CERTIFICATE-----`);
const log: string[] = [];
Object.defineProperty(crypto.X509Certificate.prototype, "added", {
  configurable: true,
  get() {
    log.push("get");
    return (x: number) => {
      log.push("call");
      return x + 1;
    };
  },
});
console.log(certificate.added((log.push("argument"), 1)), log.join());
console.log(certificate.checkHost("a.test"));
