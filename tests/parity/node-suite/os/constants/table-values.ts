// Members of the built-in constant tables are present wherever a program tests or stores them.
import * as os from "node:os";
import fs, { constants } from "node:fs";
import crypto from "node:crypto";
import * as util from "node:util";

const errno: any = os.constants.errno;
console.log(errno ? "errno" : "none");
if (errno) console.log(typeof errno.ENOENT);
const signals: any = os.constants.signals;
console.log((signals || { SIGINT: -1 }).SIGINT);
const { priority, dlopen }: any = os.constants;
console.log(priority ? "priority" : "none", !dlopen);
const exclusive: any = fs.constants.O_EXCL;
console.log(exclusive ? "exclusive" : "none", fs.constants.F_OK ? 1 : 0);
const padding: any = crypto.constants.RSA_PKCS1_PSS_PADDING;
console.log(padding ? padding : "none");

// The forms a program guards a flag with. Losing O_NOFOLLOW would follow a symlink.
const noFollow = fs.constants.O_NOFOLLOW;
console.log((noFollow || 0) === fs.constants.O_NOFOLLOW, (noFollow ?? -1) > 0, noFollow ? 1 : 0);
console.log((constants.O_RDONLY | (noFollow || 0)) === constants.O_NOFOLLOW);
const readable = constants.R_OK;
if (readable) console.log("R_OK", readable);
else console.log("no R_OK");
const { COPYFILE_EXCL, O_NOFOLLOW: renamed = -1 } = fs.constants;
console.log(COPYFILE_EXCL ? COPYFILE_EXCL : "none", renamed === noFollow, !renamed);
const noTls1 = crypto.constants.SSL_OP_NO_TLSv1;
console.log(noTls1 ? "option" : "none", noTls1 && "and", !!noTls1);
const { SSL_OP_NO_SSLv3 }: any = crypto.constants;
let options = 0;
if (SSL_OP_NO_SSLv3) options |= SSL_OP_NO_SSLv3;
console.log(options === crypto.constants.SSL_OP_NO_SSLv3);

// A class method under a computed key runs on an object stored in a table.
class Counter {
  [util.inspect.custom]() {
    let kept: any[] = [];
    for (let i = 0; i < 10; i++) kept = i ? kept.concat({ i }).slice(-4) : [];
    return "Counter " + kept.length;
  }
  ["to" + "tal"]() {
    let kept: any[] = [];
    for (let i = 0; i < 10; i++) kept = i ? kept.concat({ i }).slice(-4) : [];
    return kept.length;
  }
}
dlopen.counter = new Counter();
console.log(dlopen.counter.total(), util.inspect(dlopen.counter));
