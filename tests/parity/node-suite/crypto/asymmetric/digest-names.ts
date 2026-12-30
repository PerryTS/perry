// Every digest that signs, by each kind of name OpenSSL has for it. RSA PKCS#1
// v1.5 is deterministic, so its bytes are printed; the rest was made by node.
import crypto from "node:crypto";

const rsa = crypto.createPrivateKey(`-----BEGIN PRIVATE KEY-----
MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCly8h+13aK3dLe
CIxctE9v6keJpGSuI7SLPjcIfELiovHoKRnbIzk1TF89/5/UBbOCfUkS8HZD+3tC
QYeikW3CWJviazC9axzyoPMX6E8Q5R5oWldSFoEgIThDm/b1vcyiV+0zb+K63CwC
+3/ehjZHZraSfO8frshpi0gbtHc6dC1wl3zmzWhOy/KYmiLT7PenIXrCw1d8w/p0
zGwEg9lAMpBnT9h32f18pp/mugNo84wKEaUqj1axp3cyGwygRMyuAOZdv6gQNG/d
X5cYInI8g9lgWQ2zQn9R2t+RJfdPFzAIxOMm8OM09LEbZ84H9+Jx71X+qPd3Kkp2
JLN8Gn2rAgMBAAECggEABapeihMTznABFixFm59fvYvMcQQompjGwSFZoRUZ9gOq
b4wEAayE9nDLKmOzUvv04+cjGZ4U9ILB9gQmPeRpU0RS41xVWIux/AqK9AywsvuZ
W+iGZlw1gmMQOKM6P7CCLyQBC4ptvYPrjxiICJMehLcaUwwo4bTHzW+Agc3bayhi
FosFLUuwmtEMKgzb7PVfGccH5XrPD/N1bJeztLz7svzXP2tAbLBc1l7jjHbnD/I5
K/cRhplGy2q0/xOP5VFUUnOQTuJUIkDWTXzLibT2RgnTxmkRjHTRDTmre2CAZB2w
kYXwN5SQPDM0tBxw7oWNQY7c8xc9cvMctTH5/fJMGQKBgQDPL8edqtqmowtQo5PT
fAeYmt/Rsxtuq+tDxB/6mQtJ3kigh/BnpLXmruktPAT2r4IT/gXpeZtLCIvMQvZJ
mZdaI1HV80h4tToaCMdee8Pk+6p1Usbu33I/zo21Gjl6WKvDYa3/9b5eWatKWQxN
s88BjpiTXJDl0s//Ocxg+wqmKQKBgQDM25O4GocHkk0CT3Exlgwds7UYSOcBIme7
MxaaosakTgTjNiKWf0LHVKiYaAMfCA6E4rHitZsCYReBWYDmXKvGINg+X/2OSBAM
So15FQZc5k2cCdD/C8jCgj9PfvwPnEam+/b3mDeDOeLRbrjjf3xLPfld/Mc/DxzG
xWITEfm3swKBgANzxFu4MRR9uv6I+zmW43mDex8/YMGjU7Q5XF8MlceRUJx8J2FS
uUUyvOfoDB0gJ4a1wNt3D0NczReGNhxb1s3FsONjvl1kh6dPZiMI5Oa32stBqdbp
Gjo98taFrVeAirwisIeHTLi9vcDrYu0YheZ8vcYW0MNDk/uotuMWy8KhAoGADKgQ
Q1KYPxaB3X+s/aRIkVk1+g8e/onyoLUyU1F1Nld/o84HawbnyErps6jRcIxd4UXk
OZ6Aui/ndN1jwle9YRtMYOYrUywOmcPNY8qxvvGXn+lXWTqQJ7xGTxIIXqqIDu8I
PhnQbDIaWlgd4ihRNJDapDzmznWPkJRHT+hPZlMCgYA1EJzs1y+bEkRgyh44eGop
xB4WLkP9Fv1z0Q/cRHrVS4DBiO2nqsh5jBux59eGR6HdHH9kZ4hvyqLg+KgoFZaU
TbwGGgfn0yeoyy5wni25k4wIugYueWWXzQYM0WijTIliDTipEfMRmNc3RZsq3GKA
dyEbgft/SQsR7nBGwoxl0A==
-----END PRIVATE KEY-----`);
const ecPublic = `-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEAvECBbSr+nt/awol0Q6Mm/M1McPf
yX93dq1V0vCObHZxJPjKHd5fIOGIyrKBcOhrwEDU/YkGbAChzRxolMMNAQ==
-----END PUBLIC KEY-----`;
const data = Buffer.from("signed text");
const attempt = (name: string, run: () => unknown) => {
  try {
    console.log(name, run());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const short = (bytes: Buffer) =>
  crypto.createHash("sha256").update(bytes).digest("hex").slice(0, 16);

const names = [
  "md5", "RSA-MD5", "ripemd160", "rmd160", "sha1", "dss1", "sha224", "SHA2-256", "sha384",
  "sha512", "sha512-224", "RSA-SHA512/256", "sha3-224", "RSA-SHA3-256", "sha3-384", "SHA3-512",
  "id-rsassa-pkcs1-v1_5-with-sha3-256", "2.16.840.1.101.3.4.2.8", "1.2.840.113549.1.1.11",
  "sha256\0ignored",
];
for (const name of names) {
  attempt(JSON.stringify(name), () => {
    const signature = crypto.sign(name, data, rsa);
    const stream = crypto.createSign(name).update(data).sign(rsa);
    const checked = crypto.createVerify(name).update(data).verify(rsa, signature);
    const other = crypto.verify(name, Buffer.from("other"), rsa, signature);
    return [short(signature), stream.equals(signature), checked, other].join(" ");
  });
}
for (const name of ["sha3", "", "\0sha256", " sha256"]) {
  attempt(JSON.stringify(name), () => crypto.createSign(name));
}

const pss = Buffer.from("gPcjQmzXUIslaHGigBbrIlbxo8Rl14FgBrTza1ZIK/eXrDrc1DaWmSTcQWXYrSx3LmVN+m7xTwtV5/c/LNCwUycfSQwkARL204vCJD8i4V9XtEEUMjim4vYqcO/Bny9zu7fTqvahsXInnERsF8uvntlaYsl/0Pt1zMgRy7KrhZA+BeaxKA1vXf9i5bRDN1B8QWnxfRLnkHSbe2odmB226gquNFSg2U1OrKx1Hw7XurDKrBWMBIiR+nVGeITkXWdKYbpFRxUduKOqaj3OwpW4hGNYjAgocNmg8lOO2ERsWdj4tVDWFVEyjaRRgwYn06oYXjfpYR9cobY2RrpkgisVxw==", "base64");
const ec = Buffer.from("MEQCIFPbbiB5d24yiLDygr2PziqvUPdWgDtClGP3wmmKVkWHAiADRS1IBUlnrGnO6vyiuebD4bttdAyslum3apCoGpq44Q==", "base64");
const encrypted = Buffer.from("N0scQUvRFdNMu/KSVFi5ceTp8JMZv37y5ZQHfsTWhCrAFqDs8C3odQPxXiVabv1DayPLi5odu3YWYh8/Rp24F+xjyjOLO2R6/868znz68CMn11xiGSaq/a+Bgi+ONqRzrqDgSW7Ebm4zIum5b/cIQq0MxFfHu0yrTHSIxm7eIwVAnwGWiU7bYuDWCgmKOg735VziorAfdbxP7Ti+eVZrI6tjVZF3Pe3WeQErnUILp+GoM+Wtbcuibw5YR0ZTqXxnCZLFhQS1s8yG5Fny/ti5ZVDZ5JnwlCJXc1MYqw+TaKQGuS+zI9SY+zXdpymEyf9KguBeG1jT/QsnWoZrb5qDkA==", "base64");
const pssKey = { key: rsa, padding: crypto.constants.RSA_PKCS1_PSS_PADDING, saltLength: 32 };
for (const name of ["sha3-256", "sha256"]) {
  attempt(`pss ${name}`, () => crypto.verify(name, data, pssKey, pss));
  attempt(`ec ${name}`, () => crypto.verify(name, data, ecPublic, ec));
  attempt(`oaep ${name}`, () =>
    crypto.privateDecrypt({ key: rsa, oaepHash: name }, encrypted).toString());
}
for (const name of ["md5", "ripemd160", "sha512-256", "sha3-512"]) {
  attempt(`round trip ${name}`, () => {
    const signature = crypto.sign(name, data, pssKey);
    const sealed = crypto.publicEncrypt({ key: rsa, oaepHash: name }, data);
    const opened = crypto.privateDecrypt({ key: rsa, oaepHash: name }, sealed);
    return [crypto.verify(name, data, pssKey, signature), opened.equals(data)].join(" ");
  });
}
