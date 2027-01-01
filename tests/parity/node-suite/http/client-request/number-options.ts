// The numbers that `http.request()` refuses, and what it says of each.
import * as http from "node:http";

const values: any[] = [NaN, Infinity, -Infinity, -1, 1.5, 2 ** 60, "5", null, {}, 5n, 0, undefined];
for (const name of ["timeout", "maxHeaderSize"]) {
  for (const value of values) {
    if (name === "timeout" && value === 2 ** 60) continue;
    try {
      const request = http.request({ host: "127.0.0.1", port: 1, [name]: value });
      request.on("error", () => {});
      request.destroy();
      console.log(name, String(value), "taken");
    } catch (error: any) {
      console.log(name, error.name, error.code, error.message);
    }
  }
}
