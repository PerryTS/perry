// A public key never throws in createPublicKey, whatever its type and the text
// around it.
import { createPublicKey, createSecretKey, createVerify, verify } from "node:crypto";

const rsaKey = `-----BEGIN PUBLIC KEY-----
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC5BhOMzlAyXJrEnZmySmr6gefS
bVJoGcJu69yIt+t4gt/OnN3jHA6O+lp3zwIgbrJMs3887KLb9nBopHUwZBgfowKe
vEcsiHZs7FqLHTyf/Ee/Ihj9zxG/gzdIwhswT8F/n900v9GLPbeu3zL4cTrJqT5+
mB/neyufYbeWt4AOXwIDAQAB
-----END PUBLIC KEY-----
`;
const rsaCertificate = `-----BEGIN CERTIFICATE-----
MIIB2zCCAUSgAwIBAgIUR/b7Hqllvd5LxE59OSZxeS2ylrYwDQYJKoZIhvcNAQEL
BQAwDzENMAsGA1UEAwwEdGVzdDAgFw0yNjEyMjkwMDE2MTZaGA8yMTI2MTIwNTAw
MTYxNlowDzENMAsGA1UEAwwEdGVzdDCBnzANBgkqhkiG9w0BAQEFAAOBjQAwgYkC
gYEAuQYTjM5QMlyaxJ2Zskpq+oHn0m1SaBnCbuvciLfreILfzpzd4xwOjvpad88C
IG6yTLN/POyi2/ZwaKR1MGQYH6MCnrxHLIh2bOxaix08n/xHvyIY/c8Rv4M3SMIb
ME/Bf5/dNL/Riz23rt8y+HE6yak+fpgf53srn2G3lreADl8CAwEAAaMyMDAwHQYD
VR0OBBYEFCL7Bx0MRtrnJKN9yu6t1Sr2VCslMA8GA1UdEwEB/wQFMAMBAf8wDQYJ
KoZIhvcNAQELBQADgYEAouYIXFG3wxC06gIqYAJQAsIY0tGMszX3+3uqYjy4M/K+
+ewY6dfuZf2ecZyQcLd94HtflOBDAtp7ErSSoyEjCUj+fUfArNrysW4+2D7SIQ/2
Cpt1hv+48oGY8Xvoshy3GpdncyZ2HSjrELztKWQFwPdbUjfNvDYgINC4+QdLqp0=
-----END CERTIFICATE-----
`;
const ecKey = `-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEBPDRlhEdIuuK1RZUets7+gZYLzve
z8eNWhxdV6LhrH+wdBggtqqIlpBcPRRxRqVIY7jI+UAbqp3JbPVT68U6OA==
-----END PUBLIC KEY-----
`;
const ecCertificate = `-----BEGIN CERTIFICATE-----
MIIBTTCB9KADAgECAhQFlZtYMlmI2KFeEJYROhYiuywXUTAKBggqhkjOPQQDAjAM
MQowCAYDVQQDDAF0MCAXDTI2MTIyOTAwMTYxNloYDzIxMjYxMjA1MDAxNjE2WjAM
MQowCAYDVQQDDAF0MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEBPDRlhEdIuuK
1RZUets7+gZYLzvez8eNWhxdV6LhrH+wdBggtqqIlpBcPRRxRqVIY7jI+UAbqp3J
bPVT68U6OKMyMDAwHQYDVR0OBBYEFM06v+YA+kUuBg724+0g/Rc2l4NBMA8GA1Ud
EwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSAAwRQIhAPo+TuiRXWZ9inITeNRkuequ
Z1l3R12uJoEzuPFf3G7EAiB65cr75uW6iaJDjXlDU2l2Q8cJ9fWV22aEiev4zi71
kA==
-----END CERTIFICATE-----
`;
const rsaPss = `-----BEGIN PUBLIC KEY-----
MIGdMAsGCSqGSIb3DQEBCgOBjQAwgYkCgYEAwLE/JGmmXBPbBjhhViRQbHOjN8FK
9BswZYBESWo8GEM2G9VsD7BnB2+5uB9ASUAvLg+XP3QTCJEeejoTc2DPlmwr+/s/
48LKNdnC8FHy8pb5K9QtyyrCOISpj8d2N0NwTfT1BAm56dtUVjd2Kftaybf+3Xio
eS8waD9CTKD0LLcCAwEAAQ==
-----END PUBLIC KEY-----
`;
const ed448 = `-----BEGIN PUBLIC KEY-----
MEMwBQYDK2VxAzoAthbH4IXh62rCHc0vILLyq2oPzNrBhgWZv+ddCezsZ6x306WB
dcsZKeUji/Rm6tpHT4xA1FsbwZ4A
-----END PUBLIC KEY-----
`;
const p224 = `-----BEGIN PUBLIC KEY-----
ME4wEAYHKoZIzj0CAQYFK4EEACEDOgAE00u+aq3czrXLMfNUMJ2hNe89POjoXnQF
Q79MaRkpmqW2KSke1yKTTkGHGHPhP3OG9TQBCLfDDEY=
-----END PUBLIC KEY-----
`;

function show(name: string, text: any) {
  try {
    const key = createPublicKey(text);
    const spki = key.export({ type: "spki", format: "der" }) as Buffer;
    console.log(name, key.type, key.asymmetricKeyType, spki.length, key.equals(createPublicKey(text)));
  } catch (error: any) {
    console.log(name, "throws", error.name);
  }
}

const body = (text: string) => text.split("\n").slice(1, -2).join("");
const wrapped = (text: string, width: number) =>
  text.split("\n")[0] + "\n" + body(text).match(new RegExp(`.{1,${width}}`, "g"))!.join("\n") +
  "\n" + text.trimEnd().split("\n").at(-1) + "\n";

for (const [name, text] of Object.entries({ rsaKey, rsaCertificate, ecKey, ecCertificate, rsaPss, ed448, p224 })) {
  show(name, text);
  show(`${name} bytes`, Buffer.from(text));
  show(`${name} in key`, { key: text });
  show(`${name} text before`, `Subject: CN=test\n${text}`);
  show(`${name} text after`, `${text}more text\n`);
  show(`${name} byte order mark`, `\uFEFF${text}`);
  show(`${name} CRLF`, text.replaceAll("\n", "\r\n"));
  show(`${name} 76 characters`, wrapped(text, 76));
  show(`${name} one line`, wrapped(text, 100000));
}
show("certificate before key", rsaCertificate + ecKey);
show("two certificates", ecCertificate + rsaCertificate);

for (const text of ["", "secret", "-----BEGIN NOTHING-----\nAAAA\n-----END NOTHING-----\n"]) {
  show(JSON.stringify(text), text);
}
console.log(createSecretKey(Buffer.from("secret")).type);

// A key that cannot check a signature refuses it.
for (const text of [rsaCertificate, ecCertificate]) {
  console.log(verify("sha256", Buffer.from("data"), text, Buffer.alloc(128)));
  console.log(createVerify("sha256").update("data").verify(createPublicKey(text), Buffer.alloc(128)));
}
