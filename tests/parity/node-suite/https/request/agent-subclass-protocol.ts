import * as http from "node:http";
import * as https from "node:https";

class Plain extends http.Agent {}
class Secure extends https.Agent {}
class Named extends http.Agent {
  get protocol() {
    return "https:";
  }
  set protocol(_value: string) {}
}

function check(label: string, create: () => http.ClientRequest) {
  try {
    const request = create();
    console.log(label, "accepted");
    request.on("error", () => {});
    request.destroy();
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

const host = "127.0.0.1";
check("https, http subclass:", () => https.request({ agent: new Plain(), host }));
check("https.get, http subclass:", () => https.get(`https://${host}/`, { agent: new Plain() }));
check("http, https subclass:", () => http.request({ agent: new Secure(), host }));
check("http, http subclass:", () => http.request({ agent: new Plain(), host }));
check("https, https subclass:", () => https.request({ agent: new Secure(), host }));
check("https, protocol accessor:", () => https.request({ agent: new Named() as any, host }));
check("http, protocol accessor:", () => http.request({ agent: new Named() as any, host }));
