import tls from "node:tls";

// Two identities, both of `localhost`, whose certificate an unknown CA signed:
// a PKCS#12 file that carries that CA, and its key encrypted with PBKDF2
// HMAC-SHA1. The passphrase is "pw".
const pfx = Buffer.from([
  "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",
].join(""), "base64");
const encrypted = `-----BEGIN ENCRYPTED PRIVATE KEY-----\n${[
  "MIIFJzBRBgkqhkiG9w0BBQ0wRDAjBgkqhkiG9w0BBQwwFgQQ2JNL2YKyBk1pcDOHmmCucAICCAAwHQYJYIZIAWUDBA",
  "EqBBAwXnOFjdNACb3mOiz3wmgrBIIE0EtA03yxEpByeN4nYqUa7kkoVeYSGT8qLJkhMo/FQ+2RQmVBpuz1MGoOqasE",
  "OSV/gw1R0sZvvcy7TMex1dPTeul3zBQznAwK946tqKevhicuJyI1WPH5RoaKP3uwtG6U3AmmRjKsRYlMrfXKnBk4qP",
  "PEuUeZ3BUTW3OhzRODr7J4rapDJv5YSaQ8kVJA+fBBV8J4xn7Ul0bHkeuomVVX7bwxRdiQPnNFjzM73XbQaep0/KGw",
  "ZXxueRt2KGo6zd0uIOmRW0LXF3hyoNSYXCaQeWg8kxZlOJDdwOzHKXUG7XgNikI1oSRbQDAM5oX2OMBFqwN/nsvKMe",
  "4DRVTus0gguF7RrnYAZ+2A2s2Yp7Be2ABp4gftI0VjYqspOqu04lBf6bI2WhehpPt4oBYCw3gDGtH13bsDoTwuER3X",
  "ZprC2hues6S0FX7GFPU5t9s3MGp2t+gElVgah4P89L1WPASk0/KBNPyD7+srW2Rsw55QzkH4THGBy5Fv3zUfEeJQBr",
  "HYze6cfY1UGUks8C71SyT8ooS6yX/nRUsbOULmkMJzAQpW6ExrUo/JQFRVMeTFybZ3j5P3oy2rabOJETNUeEdshC/D",
  "CSuY+zcF3fw2yfiq5J78/f6DoDDMHN9s1F6g5/BAcsraTYdTLEv7JloVrFUo+5kZd1z9v5K7rmbul6FnLSBEduV8kl",
  "vOLMEaDhXMTFQCbKHfQDbWe6bMg1JhkBYHLrOdot/pjoPXpoU/hbIsQifu3lX3cBDBkKBdjnhANH10tuWkzDd+gAww",
  "cAeD3W2mE10O2kC4dzoKAFEQ+BPQLBEiVEK1/0aXoh6gv4N+h9qOj9+brT4XecO14M+mxtISplMd5Z22KVltehP67b",
  "ejZwEoaR6IaRHIfLwV9eKNqju0WHro7L6gGGKC/6DcL3Y3GNSGOIFx4N5Z3msHTjqSNVKci+AZzDSf+fB4F9tlSneR",
  "dpZOBkmldUXLDQXj2L38QFbMQRaXeQC4OKEW6wV0fccycSQvqvst/Kf/N+Nr2QiTc+Fg6oPpra0OxddGURelV+on2+",
  "y8Lc3IALmHFQjl9orjgnR71VWsfgTRuJGbASFuH8CPTfnq2SGfjcXoUjRqcZFcJLq9YaxBfmGksfHrqKNA4J9SuU60",
  "2GWDqrnpXDg0QwdH4gNjbCKgO4REuLKRypoTqSc7Te3rCZ136dwzuimYGtDesM9IipzVBY4gYj+EDpVej8rgc1w/WG",
  "3Z98fRLDzddoqb+otBc3RfNV7IqYig4dfYYS/oK5ooaGlUqKp0YzQ6oQGGDCgxLedxWyD4rfTSsiT5YaywQOgSQLPZ",
  "vTktdr51qFLz5xWBY4WdRT39pAdYbAZRK28YmrRw5rqLAVdUfiNhUtjznURc8O7ZJQVv1fToAp0Wf7qCvghFaanrrO",
  "FWMvBVilB+6p+ZEXb6I6wCXLerXVEWxgGllEQ+SdKOwjok4yzoBmqkFPYUjN7FwMc8rn3RN8uon9pN8g4IRgXv6srD",
  "XPtE7WxtZ5muOQAsmVz5ZfnFaRvTSOL5o07ol4zNLz2LT+JOSwfiocy6GN4oL0tDh1UgXKhnRTUphnGykylSZ2CXmQ",
  "9YiC7Ap5SjGlEE1HSkFcxxpwUG+mxR24tWsJx+j4/lFLOASwwcXIC7",
].join("\n")}\n-----END ENCRYPTED PRIVATE KEY-----\n`;
const cert = `-----BEGIN CERTIFICATE-----
MIIDFjCCAf6gAwIBAgIUL4x0OuP5LRqu0+dNPRGj6pI2VQMwDQYJKoZIhvcNAQEL
BQAwETEPMA0GA1UEAwwGcGZ4LWNhMB4XDTI2MTIyNDExNTMxNloXDTM1MDMxMjEx
NTMxNlowFDESMBAGA1UEAwwJbG9jYWxob3N0MIIBIjANBgkqhkiG9w0BAQEFAAOC
AQ8AMIIBCgKCAQEAtQ8xbsfqF5Oua+y4ggg/XYKqloF+Bj3haDEXfmPyy4dta38p
65ZHXVD/QSFOCNZ1jdZ1R05zGMVPkb+6ViMunA9yoRtnfR8pofbHD5/vaa1Dg2wd
9yynCRAneHvFsCJFeYOop7qK73LQ22GmmkI5b1eSpeTXpO5zn42Vka2+GmOVHhD8
iKb8c7ojJT5DtasIJkv19+zxKwHk8Usvi5L3Q1DxsdHzf8mA1E4/y5KuRP4BmsZi
8pGRScodLHdfgNQufNyOA2itML0ci3bXbopoLg/DJ79MTIe/pSe/phc0INbIvl1C
zu1tX4K4y8qQIVsGha6xtkOMZlE+2cKFeRXgDQIDAQABo2MwYTAdBgNVHQ4EFgQU
iy+REf+TdnHnph/YrhT3KfJ1tMUwHwYDVR0jBBgwFoAU1g/eqjimFa4CaMyHhkZp
/S+DAy8wFAYDVR0RBA0wC4IJbG9jYWxob3N0MAkGA1UdEwQCMAAwDQYJKoZIhvcN
AQELBQADggEBAGPCn2olJVXMzB4xWX0xjCauCYMFiaZCe2TWKNCapnZymwpC7DHG
NE4IJx/HKZlJEdGqA9Gyujt9Gy86K61U+8P1RpRTkY+sojSniGJaCdUvJnnNeJtz
SAdadyhWqIoE69XVV7zQUeUqpF1b7GVfXPGutOUg9n5d5zdKe131aX5yMX04R+sO
Ux5hQQZDFK01M3Zf77zSdHRd1MYFQ4wovduDO1r3c7kGWdmP2t/FkxV/P4SNQzx7
L6Jxb8s/lqe5buLXQqwzkizgqkePabeuib84U6VNituECwIM8GPauPMayuYwDUee
5zwtuWGGD/FQGEYRdT+Y7H9AumZVirwKEs4=
-----END CERTIFICATE-----\n`;
const ca = `-----BEGIN CERTIFICATE-----
MIIC4jCCAcqgAwIBAgIUdUwgV86EpSQJo0go2MRYczv3OMIwDQYJKoZIhvcNAQEL
BQAwETEPMA0GA1UEAwwGcGZ4LWNhMB4XDTI2MTIyNDExNTMxNloXDTM1MDMxMjEx
NTMxNlowETEPMA0GA1UEAwwGcGZ4LWNhMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A
MIIBCgKCAQEAuKj1slOBtBvnv5w6s7L4wmtYEWU/ezNOvrlxOUN39a1H0wbyYzcf
0kjcOB5BRogcO+x04h5YPhhbGOhxHHv03+mTyWpkOg3aPnXTOWlp6+KwdJRU516c
Fao27fqIouq2VXmL4SVBp/Erxqp7dXdyON19rxWwKvqAzhJNjQ1L454uaySGufbu
uGTIdU5+aRumyL1DvzlsdYDN5QPcggrgu02P7W/vJbfbGCqjtc/agDDTfQhHUglM
qs72dORGPnKpE5dZkJPcRggEUXxI07uOb0jeNT4gafRWHSWxWffL6zqNLdcpS+9/
4iQlOZ60lett6v54Q/xMVQL1Jw2Ey979LQIDAQABozIwMDAdBgNVHQ4EFgQU1g/e
qjimFa4CaMyHhkZp/S+DAy8wDwYDVR0TAQH/BAUwAwEB/zANBgkqhkiG9w0BAQsF
AAOCAQEAlnZXpF4HEfgil1pQKewdFcnh9Q9TN/hTbXD7RVWliBz2rrIzqSl53/I2
NJmGvRKPlOIS+rIXERa9pLEdokxxI3F32w85G2L9hc9Fc+3ABtxbJFz4vBBpbEQD
TyAw03929QHckQmgqXOstCYeE1+6ltwdRWMioJo80ml8d7w7WnDO6RhZk7Vl4dql
+8WNxhL3E5AbzXMvpkJOMUj1phx4zAindn2NlYiqHuL3f8uZZ3HRR4oBoiQOebZb
tbw1i/ugZm+/nhkPDGvIMAyZbnC7x8iU84R3fzSP/CD9j8ZmVr8noLRfiJm3tT6L
CPsBuazuaggJ2JiKviqkEv7UfVygKw==
-----END CERTIFICATE-----\n`;

// The server trusts the CA of its `pfx` too.
const server = tls.createServer({ pfx, passphrase: "pw", requestCert: true }, (socket) => {
  socket.on("error", () => {});
  socket.end(`authorized ${socket.authorized}`);
});
server.on("tlsClientError", () => {});
await new Promise<void>((resolve) => server.listen(0, resolve));
const port = (server.address() as any).port;

async function connect(name: string, options: any) {
  const answer = await new Promise((resolve) => {
    let socket: tls.TLSSocket;
    try {
      socket = tls.connect({ host: "localhost", port, ...options });
    } catch (error: any) {
      return resolve(`throws ${error.code} ${error.message}`);
    }
    socket.on("data", (data) => resolve(String(data)));
    socket.on("error", (error: any) => resolve(error.code));
  });
  console.log(name, "|", answer);
}

await connect("pfx", { pfx, passphrase: "pw" });
await connect("pfx and another ca", { pfx, passphrase: "pw", ca: [] });
await connect("pfx, wrong passphrase", { pfx, passphrase: "no" });
await connect("pfx, another host", { pfx, passphrase: "pw", servername: "other.test" });
await connect("key", { ca, cert, key: encrypted, passphrase: "pw" });
await connect("key, wrong passphrase", { ca, cert, key: encrypted, passphrase: "no" });
await connect("key without ca", { cert, key: encrypted, passphrase: "pw" });
server.close();
