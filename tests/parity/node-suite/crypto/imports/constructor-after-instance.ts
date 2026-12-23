// The constructor stays constructable when an instance reads it first.
import * as crypto from "node:crypto";
import { Certificate, X509Certificate } from "node:crypto";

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

const named = new X509Certificate(pem);
console.log(Object.getPrototypeOf(named) === crypto.X509Certificate.prototype);
console.log(new crypto.X509Certificate(pem).subject);

console.log(typeof new Certificate().verifySpkac);
console.log(typeof new crypto.Certificate().verifySpkac);
