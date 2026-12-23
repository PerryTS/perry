// parity-node-argv: --expose-gc
// A call on a certificate that nothing else holds keeps it until the call ends.
import { X509Certificate } from "node:crypto";

const hostPem = `-----BEGIN CERTIFICATE-----
MIIDQTCCAimgAwIBAgIUdM+DrVg0qioOfxnnJUQ14DHSQcAwDQYJKoZIhvcNAQEL
BQAwHjEcMBoGA1UEAwwTdW51c2VkLXN1YmplY3QudGVzdDAeFw0yNjA2MDMyMzAz
MjhaFw0yNzA2MDMyMzAzMjhaMB4xHDAaBgNVBAMME3VudXNlZC1zdWJqZWN0LnRl
c3QwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQCyPe7y2KXjojSt4kCi
Cw4uLwKbM4P9pfG37XfJpPkMjOloI8dTKOlw5wUokg5wDYjZg3+4etfj3RyMyweo
168rkbXZHC21v5zw34FWBthCj3bLl/B2KU76Ki0DrFSQ3XHmuMTzYieLhryewQfC
5B2u7TINIuugFWXGh/9qB3WqJn4XAJ3V4POhy9sak52Cggb8gUKVOdm1rqiXP5Xa
TioaTJqsXNrM7vJ01CioL50uBdkzrokqeZASd1/Ouo+iELPLARjmdgY1t0qsus4I
cYsHYk6SjBQspUSut6WY1bU6DjaeiD7RaIhET1RUe8OC+uagIoMimNs1xHJlJzkt
M/03AgMBAAGjdzB1MFQGA1UdEQRNMEuCDiouZXhhbXBsZS50ZXN0gg9mKi5wYXJ0
aWFsLnRlc3SCFCoubXVsdGkuZXhhbXBsZS50ZXN0ghJleGFjdC5leGFtcGxlLnRl
c3QwHQYDVR0OBBYEFMrzNiJDY7M2fpUFtLH5xvt9bHDdMA0GCSqGSIb3DQEBCwUA
A4IBAQAbV7JZllcIGWs/QZIo6f3yVyA4dzmyKEG+7PIS+SPUi5h/R9+6h5+Ess1E
7+n+IW5EP8UNq4kFJaoQRwNWRxiELUghxJKe96dsGah3NnkADTJv9hksw9x2GEtb
0r9R20cFOb6pQxL/bvNHXWUkac+OSWUeG0/7ya/lhXKwy82BP0dC7bmsPyOmc9VF
fDesTnn9TS09mCm5dIvrqx6Cv+oIyzsjm7bx4tWYGKr655r22Grmftr2hj0JQpjH
sTpZDRKnqL+RSjqPykoAaHVgEOz87TwLbtnmxbTRVjaxC2nwm+08gQnvabO4PS6z
JNYX4btmoYsWnMu+LjpBMYBf/TKz
-----END CERTIFICATE-----`;
const emailPem = `-----BEGIN CERTIFICATE-----
MIIDnTCCAoWgAwIBAgIUUNvkWDKHEHp/+ocqD2MFMOEPGVgwDQYJKoZIhvcNAQEL
BQAwWzELMAkGA1UEBhMCVVMxDjAMBgNVBAoMBVBlcnJ5MRcwFQYDVQQDDA5lbWFp
bC1zYW4udGVzdDEjMCEGCSqGSIb3DQEJARYUc3ViamVjdEBleGFtcGxlLnRlc3Qw
HhcNMjYwNjAzMjMyNjM5WhcNMjcwNjAzMjMyNjM5WjBbMQswCQYDVQQGEwJVUzEO
MAwGA1UECgwFUGVycnkxFzAVBgNVBAMMDmVtYWlsLXNhbi50ZXN0MSMwIQYJKoZI
hvcNAQkBFhRzdWJqZWN0QGV4YW1wbGUudGVzdDCCASIwDQYJKoZIhvcNAQEBBQAD
ggEPADCCAQoCggEBAKIsxn//feq0AfvKrJy5OYhS3QSUJG4JLWnjUffPTVlnKhDy
Hve8Csm4gHqdxKpHdqxB8dsGKEhD8z88xkDxJW7Ehw/XVGBdzbv1/NLXVXETWPVm
xZjyjmywLkZ5vkg+4PpXww5wty7TrCvIz+2AWWrm838Z+LQd0si+U+j77NkRPsFB
co3J15joi8h2o/mbtP6plYe6BwIlT3PJ9Rf9puDF59izWcqGMm+nM9V1MoeL3/Ai
f9F2V3zZu9RSLRNSruv6kEohM+HwTvsNKLUj5ucrzfhsE6xGUAQ9rmg5Fxs5b+Z+
YcFn80TYtVrvLKuKuKo1yi2MjAK12437nVbsUdMCAwEAAaNZMFcwKwYDVR0RBCQw
IoEQc2FuQGV4YW1wbGUudGVzdIIOZW1haWwtc2FuLnRlc3QwCQYDVR0TBAIwADAd
BgNVHQ4EFgQUu1y5db60rsLIfa5hCv2tiF3sUPgwDQYJKoZIhvcNAQELBQADggEB
AHIGCQu7o6+WPuieEqz3gXYlwO9CMBDfQlI47BPwC4jDSnxLlXcI8F2hwdJbloRQ
ZJx0M2IkzSRQvBU+9IBZ0+px1CkHfFwHdvR2ysUl0G6OOplmTqrs9vn8bblEQD+j
43alpVbxOExcg7AM1E2AJMMdz4YIDWJmdV7OErpZT+AtkNwzybpLj/0hlaVE9CT0
P1K2nA/MKJVQrwUjittQckZQrFjoArZvqTsG2VEub07bK/e8FjzoUlSsxrpXYs04
S6LbaoP5VykxlCrc880aXsp0mX0xTWdq7l2ctOTATGXMeoXipKfl63xTgP7mK7pb
xekK5R6VvfyLttVW5BQyjtI=
-----END CERTIFICATE-----`;

const collect = (globalThis as any).gc as () => void;
let later: X509Certificate[] = [];

// Two collections free a payload that nothing holds; the new certificates take its memory.
function free(): void {
  collect();
  collect();
  later = Array.from({ length: 50 }, () => new X509Certificate(emailPem));
}

const host = () => new X509Certificate(hostPem);
const email = () => new X509Certificate(emailPem);
const options = (subject: string) => ({
  get subject(): string {
    free();
    return subject;
  },
});

console.log(host().checkHost("exact.example.test", options("default") as any));
console.log(host().checkHost("other.example.org", options("always") as any));
console.log(email().checkEmail("san@example.test", options("default") as any));
console.log(host().checkEmail("san@example.test", options("always") as any));

// The control: the same collections do free a certificate outside a call.
const released = new WeakRef(host());
setTimeout(() => {
  free();
  console.log("released", released.deref() === undefined, later.length);
}, 0);
