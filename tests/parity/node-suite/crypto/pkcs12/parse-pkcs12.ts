import crypto from "node:crypto";

// bundle: a P-256 leaf key + its certificate (CN=perry-leaf) + one CA
// certificate (CN=perry-ca), AES-256-CBC, SHA-256 MAC, passphrase "secret".
// certsOnly: the CA certificate alone, empty passphrase. ed25519: an Ed25519
// key + certificate (CN=perry-ed25519), passphrase "edpass". legacy: the leaf
// key + certificate under RC2-40/3DES (`openssl pkcs12 -legacy`).
const bundle = Buffer.from(
  "MIIFdAIBAzCCBSIGCSqGSIb3DQEHAaCCBRMEggUPMIIFCzCCA7oGCSqGSIb3DQEHBqCCA6swggOnAgEAMIIDoAYJKoZIhvcNAQcBMF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBCq9Gb+6634V6D3K7hzUMR0AgIIADAMBggqhkiG9w0CCQUAMB0GCWCGSAFlAwQBKgQQqk0RpUMW0XwdqbjKhEBSAICCAzDuPvFRzVUxVt/QQK8AMKMUqgx0ElkpyCdVLEy+wnjIoz81rgXcA0Xnkupohc7Cc4jyrTkQ7A1vBghCwtIpB5tBoRUX+40nsxdEyzuNnnunz3e/s5cLTi9mOhnmJtl1bTSDdAQwGBylfweGWRJZjcqlkSwQsEl60Wb3hw3dSWLPTQeOq1tx3OmCx1iVZgrd0hpWP9f/24mlts3ZhBwuJum2TQzLEzBfbBACaO+dpO4lQCKbspPAiQVHKCoIk9vH28xGAYC1lrSOj85BKrOX2J9ug7y2I0XJhEhwXkZ1mKgs4gV7rGJsI6NbXgj0sd78D9QrPEgpsaXAWOtqZn9IpL+WwYoHNZmzYXr/K/LUe4FBnIRhBw4LLE/qsXe0mA33s9bf8elnykSts8VggV2x6OPMruchVFFouDP2U8/JolBSwlawXr4X+JX5tMLs0tdUVp9NnHBnEtCEv3RoSY477HjoKa9Vh+pcqjYZy3hoR2OwcftZsA+0vnY1Xvfo+m1jV0Aes2d3E0UZGuUYZJG5PpOZ50/sFNjPfj2g1arIPStCRieTahiVfmWrB7Yr4LJkloKy9fmmO+NLOYnLPKcXSDGAXEaGb7zXHQ4kZikZPXZJdYclrqCUfdvV3MIflVsO/Vb98YUhKL04xLKtuRWxCFzyDFX0LwOSSZvpXISYfMIGNBP+9G2sKuHHtK1fK+1nZ3fDvjteu2P3uL4zLILOzxQ5JThgU8laM6WtIfpsg9OIZBKrhOm/vQGxl78iTD6Wy9jnxVIkW5aIs9h14XS4VECx1enlw1qepIOveRqvtp/FmcK5UFAj6ThVpo6+j86v10mddD0oQVoT/oncbfoyUamjwS2ULV/8HuN5QAU+vTliwu1VtpEKLbYNZWNh/oc9tXriJVisjsiUoSo9U3D1W6al+v9N+k/RdDy4SAgad+Y5aUMhAGYVT+1+ML5sr66jTaSQjufpemjBto6R0CoCyzuHHKPOV7o+Yz06f427HAzf7tnwJaN8hUatFxKfJoOVIvRAM9zOJ8oGQ2J+1hfRU9fugBFIWvaO4jdTGgXSMuyGvqrp6OuTuufQqvgxrjstaxQwggFJBgkqhkiG9w0BBwGgggE6BIIBNjCCATIwggEuBgsqhkiG9w0BDAoBAqCB9zCB9DBfBgkqhkiG9w0BBQ0wUjAxBgkqhkiG9w0BBQwwJAQQIgghRkDjfBYMqYRtUPXwwAICCAAwDAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEEDdNRfzFxghl1WWKF3z7ilIEgZBQGiYCCqNtl4cBUHyWNfQ7LS2nsxE3uadcadzNy2EByXedKkJYIqA8nUlldQAen1hy3vOMMTl9OazuPzltuJc2zEvm9WP8spl+fLdJsZlksWCjkynV933aPLr/Ca5Q7Dksk/+7WrXjrNG8FeVSTg8fd4YB4zUxokOB1WucyfxhZ0U4eJrCsw4vlf9qQ8gL+IsxJTAjBgkqhkiG9w0BCRUxFgQU2YtNLGpguXzJjmy1ynPy9vQglYAwSTAxMA0GCWCGSAFlAwQCAQUABCDdB1ms19TxIaj+co2EXUyJGDrt526FanO2/7+O921I8gQQc3P3c6LiDtuVuK68n/rVCgICCAA=",
  "base64",
);
const certsOnly = Buffer.from(
  "MIICdwIBAzCCAiUGCSqGSIb3DQEHAaCCAhYEggISMIICDjCCAgoGCSqGSIb3DQEHBqCCAfswggH3AgEAMIIB8AYJKoZIhvcNAQcBMF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBDXPuRWmTyW+9AfnEr2iWqkAgIIADAMBggqhkiG9w0CCQUAMB0GCWCGSAFlAwQBKgQQ+y9qx18Yu+LJjBYNZer5Z4CCAYA5fYmAJ+P0uxHARtS9txQpmmF7+pyQKiEgol3sQnL0Lliv0L9yOip8SahlCowrLKHDaXyCp3q5rleWjBF7y5h9EKIwasQXuW+0pgwhKupmi+cnKqwTqtxkLHxMdItkZ9PbTF2T2eDcZeSWofAQlmegO3koXH90RJi92rcRBJXrYLoHRlKX7SNEOqq8ubHzeqbTjPN8vkdKPdCPScriv7ES4QpGU/a8/g0A6qnPV4qjSsmnk5Fg6fhbx7hkmC1CW/2U0GNbetQt+noL/Map0SrjQ+QbBBWmwXSR1O+vvdmMttNdT/6ORPP4nj51vu0BWkFIWb2Z7kymeBBD7WZDnazmiTzJKU6nCfJ9kRj1z/44RVYzjPXybtnl4MQVhNS+f8+Q/nTmCzoG4LSlab+mT5vx0gyhnc9Qut1ixUTDyNXkN3wPwvRzoZ2V5I2GPw0NenV/eNvx/6LFF9vQV8voKINSZT5gbnuosGaXsCVEzcyAmiELUHf7tMf6QqmNN/VugCEwSTAxMA0GCWCGSAFlAwQCAQUABCBLqQsa8e54YrhyMubCU7WOdkL2uOU+XGo3XiQAUToQ9AQQfDlD9IzjOiX+QSiQ8JMTjwICCAA=",
  "base64",
);
const ed25519 = Buffer.from(
  "MIIDXgIBAzCCAwwGCSqGSIb3DQEHAaCCAv0EggL5MIIC9TCCAfoGCSqGSIb3DQEHBqCCAeswggHnAgEAMIIB4AYJKoZIhvcNAQcBMF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBDDC9vO2kT5OPr8/kk8kjD4AgIIADAMBggqhkiG9w0CCQUAMB0GCWCGSAFlAwQBKgQQeDbv/B/3t27QCzPUdlGC64CCAXArbH+YBtYg1MNMXuAfWX9vIKKYrXDc2rTUNiUPkZhsj2O6e3GxccceUymIKo26/bsns026rBmraJP1g3hwimVEoVxLx1//ayFxSxjDy3vwam2CQKMww97H5JUsnVZiTWFopyy74adqRs7RqeEJ24gDNxiwzNlwl4k+fssWl3anSyMy+q8s/n0UAzznFdPs3DJ1BunJmTqJezH4cXnczzbOasQSONQObxXtn9bX4POEvRefenEPZOdh4epbyYFGxhuuWv+YUD+4S8BfV/jGdf1FVAIeiMM+3oPQ7XNsD1TYvBCoj0c5QLGF57bEKXDNL4vX/8Ds+k1FTKDrmGB6dM/g/rxc6WNo5ZqVpI4G/yTxVZwiY+tHP8Dr8Eh99DuxpQFdm3hU3/xDUvaFoVW7H7RKZA7RYzv6RDdnjqzAB/ARabxOkyECC8888GxaXlpJ9xWCJz0wzNecGNxhkfZyjhMGyd+Pk58yDqqKyliHsfr4fTCB9AYJKoZIhvcNAQcBoIHmBIHjMIHgMIHdBgsqhkiG9w0BDAoBAqCBpjCBozBfBgkqhkiG9w0BBQ0wUjAxBgkqhkiG9w0BBQwwJAQQmqITLL5p5G6N+vzAu0AwwAICCAAwDAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEEJ56W8mkb/w7mTF0AmHe/ZQEQKlVxIEy/SkG22ex1TJzpkCTkQTnSAws/pTOr8hsG9zYAMz5tY8SZsWKWncsLgTtY7mFRZ/t0aZxQaG5CFUWzAwxJTAjBgkqhkiG9w0BCRUxFgQUoi3OL42gvf1CEKIbm27FgzwLNFgwSTAxMA0GCWCGSAFlAwQCAQUABCD4wZ/UN5rJHEBlVU+Rx6pfq75PMXb4QjQZzvjQTbsg5gQQb7SGvTrLezkjM5p0RPJZLgICCAA=",
  "base64",
);
const legacy = Buffer.from(
  "MIIDUgIBAzCCAxAGCSqGSIb3DQEHAaCCAwEEggL9MIIC+TCCAe8GCSqGSIb3DQEHBqCCAeAwggHcAgEAMIIB1QYJKoZIhvcNAQcBMBwGCiqGSIb3DQEMAQYwDgQIAaiAxI4lVu4CAggAgIIBqHCz0dBh0CBV/tGgMSh5qXMreCamepCSiGWilBW+QsFSLfOCVYrGiudFQ8TwEZVxhRGNYYw9gPNjBzi7wMYp936WDuG2qLyDqLackwzXoD6j/3Gk97xzVwPe/7Udq274NKHgG3LAzFr00rAEGSsMftDub7hchxt86wfrty3QAsNXOhIK96vWAksRH7Bjf1TPns4a8PbihGw0bF1oNb3n7ySLhcYNVd43cddaL8LPhX71/9rPYJC8e061gP5zgaaB9RDfHqJtrw6HUve9IG33/ny4LTqgjbyBlZy+Z/0ITU0Ivi8tRgn/aklgxSZM7tMxBCOSaru4Blv7/8ker8Sy2Y3E0NzGFIKYKlzv3JVFCInR8kTpQccisxsKxXUtx92WBuwrGEbCtE5bYU7a7chwmF5lbs0ctt3aHll9hvsJ3AGRjWaEyIpHFKM4hhzG1JhPVc45UHDSpBPdbzKdiNbQ0iJ6gWzYfl97IvOcdtK24lFn2RxqAVLjVzeUvj+B0oxtj9lmf3T5EOktBamWORlAeWUVKFewqSjKADdgscRKs2X+xuGEGfPCN4wwggECBgkqhkiG9w0BBwGggfQEgfEwge4wgesGCyqGSIb3DQEMCgECoIG0MIGxMBwGCiqGSIb3DQEMAQMwDgQImCNCsMR4d4cCAggABIGQ1bCJ4W1fdxiIx7ThxOps4EZG/t0k7TopAPszaPWtmbzNFKKW3oaHYdacsLXEQxXan6T/5gU8u3u1SHFPv4Bbl6cpBPxSTvr12EfuGQ0VEf4FR+XdCuaG4AKoyPlzD2ZWhNmODaSHkheMzpLCAe/DZuF07pXtP0IkSjMFKDa/6vUEJRYBh97TBBUJ0c/DaPFNMSUwIwYJKoZIhvcNAQkVMRYEFNmLTSxqYLl8yY5stcpz8vb0IJWAMDkwITAJBgUrDgMCGgUABBTmSHidkMwg9G+p1burgFuwrrESnAQQ49fPnAuXVyFuTpJ+VwFgEQICCAA=",
  "base64",
);
function report(label: string, fn: () => unknown) {
  try {
    console.log(label, fn());
  } catch (e: any) {
    console.log(label, "throw", e.name, e.code, e.message);
  }
}

console.log("shape:", typeof crypto.parsePKCS12, crypto.parsePKCS12.length, crypto.parsePKCS12.name);
const parsed = crypto.parsePKCS12(bundle, { passphrase: "secret" });
console.log("keys:", Object.keys(parsed).join(","));
console.log("privateKey:", parsed.privateKey?.type, parsed.privateKey?.asymmetricKeyType,
  parsed.privateKey?.export({ format: "jwk" }).crv);
console.log("certificate:", parsed.certificate instanceof crypto.X509Certificate,
  parsed.certificate?.subject, parsed.certificate?.serialNumber);
console.log("additional:", parsed.additionalCertificates.length,
  parsed.additionalCertificates.map((c) => c.subject).join("|"),
  parsed.additionalCertificates[0] instanceof crypto.X509Certificate);
const signature = crypto.sign("sha256", Buffer.from("payload"), parsed.privateKey!);
console.log("verify:", crypto.verify("sha256", Buffer.from("payload"), parsed.certificate!.publicKey, signature));

const certs = crypto.parsePKCS12(certsOnly);
console.log("certs only:", certs.privateKey, certs.certificate, certs.additionalCertificates.length,
  certs.additionalCertificates[0].subject);
report("Uint8Array + empty passphrase", () =>
  crypto.parsePKCS12(new Uint8Array(certsOnly), { passphrase: "" }).additionalCertificates.length);
report("ArrayBuffer", () =>
  crypto.parsePKCS12(certsOnly.buffer.slice(certsOnly.byteOffset, certsOnly.byteOffset + certsOnly.length))
    .additionalCertificates.length);
report("Buffer passphrase", () =>
  crypto.parsePKCS12(bundle, { passphrase: Buffer.from("secret") }).privateKey?.type);

const ed = crypto.parsePKCS12(ed25519, { passphrase: "edpass" });
console.log("ed25519:", ed.privateKey?.type, ed.privateKey?.asymmetricKeyType, ed.certificate?.subject);
const edSignature = crypto.sign(null, Buffer.from("payload"), ed.privateKey!);
console.log("ed25519 verify:", crypto.verify(null, Buffer.from("payload"), crypto.createPublicKey(ed.privateKey!), edSignature));

report("legacy algorithm", () => crypto.parsePKCS12(legacy, { passphrase: "secret" }));
report("passphrase NUL (Buffer)", () =>
  crypto.parsePKCS12(bundle, { passphrase: Buffer.from("secret\0junk") }));
try {
  crypto.parsePKCS12(bundle, { passphrase: "secret\0junk" });
} catch (e: any) {
  console.log("passphrase NUL (string) throw", e.name, e.code);
}
report("wrong passphrase", () => crypto.parsePKCS12(bundle, { passphrase: "nope" }));
report("missing passphrase", () => crypto.parsePKCS12(bundle));
report("not PKCS#12", () => crypto.parsePKCS12(Buffer.from("hello")));
report("bundle type", () => crypto.parsePKCS12("abc" as any));
report("options type", () => crypto.parsePKCS12(certsOnly, 1 as any));
report("passphrase type", () => crypto.parsePKCS12(certsOnly, { passphrase: 1 as any }));
