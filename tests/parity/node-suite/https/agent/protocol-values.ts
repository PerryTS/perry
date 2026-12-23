import * as https from "node:https";

function request(agent: https.Agent) {
  try {
    const req = https.request({ agent, host: "127.0.0.1", protocol: "https:" });
    req.on("error", () => {});
    req.destroy();
    return "accepted";
  } catch (error: any) {
    return `${error.code} ${error.message}`;
  }
}

for (const value of ["http:", "", 5, 0, true, null, undefined] as any[]) {
  const erased: any = new https.Agent();
  erased.protocol = value;
  console.log("written:", erased.protocol, request(erased));
  const typed = new https.Agent();
  (typed as https.Agent & { protocol: any }).protocol = value;
  console.log("typed:", (typed as any).protocol === value);
  const built: any = new https.Agent({ protocol: value } as any);
  console.log("option:", built.protocol, request(built));
}
const object = { name: "protocol" };
const agent: any = new https.Agent({ protocol: object } as any);
console.log("object:", agent.protocol === object);
