// `tls.connect` still finds its port when the getter that reads it collects.
import * as tls from "node:tls";

let kept: any[] = [];
const options: any = { host: "127.0.0.1" };
Object.defineProperty(options, "port", {
  enumerable: true,
  get() {
    for (let round = 0; round < 6; round++) {
      kept = [];
      for (let i = 0; i < 40000; i++) kept.push({ i, text: "k" + i });
    }
    return 70000;
  },
});
try {
  tls.connect(options);
  console.log("connects");
} catch (error: any) {
  console.log(error.code);
}
