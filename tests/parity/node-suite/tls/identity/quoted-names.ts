import tls from "node:tls";

// A certificate's list quotes a name that could be read as more than one entry
// (CVE-2021-44532). The name still matches its host, and nothing in the quotes
// is an entry of its own.
const check = (host: string, subjectaltname: string) => {
  try {
    const error: any = tls.checkServerIdentity(host, { subject: { CN: "cn.example" }, subjectaltname } as any);
    console.log(host, subjectaltname, "|", error ? error.message : "accepted");
  } catch (error: any) {
    console.log(host, subjectaltname, "| threw", error.code);
  }
};
const smuggled = 'DNS:"x\\u002c DNS:evil.example"';
check("a'b.example", `DNS:"a'b.example"`);
check("a.example", `DNS:"a'b.example", DNS:a.example`);
check("a.example", `DNS:"a.\\u0065xample"`);
check("evil.example", smuggled);
check("b.example", `${smuggled}, DNS:b.example`);
check("evil.example", 'DNS:"x, DNS:evil.example"');
check("evil.example", 'URI:"http://x/\\", DNS:evil.example"');
check("evil.example", 'DNS:"x\\\\", DNS:evil.example');
check("127.0.0.1", 'DNS:"x\\u002c IP Address:127.0.0.1"');
check("b.example", 'DNS:"x, DNS:b.example');
check("b.example", 'DNS:"\\x", DNS:b.example');
