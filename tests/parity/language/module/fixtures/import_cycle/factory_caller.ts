import { plain, methods } from "./factory.ts";
for (let i = 0; i < 3; i++) { const o: any = methods(i); console.log(JSON.stringify(plain(i)), o.next(), o["ne" + "xt"]()); }
