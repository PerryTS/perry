import * as http from "node:http";
import * as https from "node:https";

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
const plain = new http.Agent();
const secure = new https.Agent();
check("http, https URL:", () => http.request("https://127.0.0.1/"));
check("http, https URL object:", () => http.request(new URL("https://127.0.0.1/")));
check("https.get, http URL:", () => https.get("http://127.0.0.1/"));
check("http, https agent:", () => http.request({ agent: secure, host }));
check("http, https agent and protocol:", () => http.request({ agent: secure, host, protocol: "https:" }));
check("https, http agent:", () => https.request({ agent: plain, host }));
check("https, http agent and URL:", () => https.request("http://127.0.0.1/", { agent: plain }));
check("https, empty protocol:", () => https.request({ host, protocol: "" }));
