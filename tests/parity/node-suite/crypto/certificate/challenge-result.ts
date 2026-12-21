// crypto.Certificate is a function whose statics and instances carry the
// SPKAC helpers. exportChallenge of input that is no SPKAC still returns a
// value (an empty one): reading a member of that result runs.
import * as crypto from "node:crypto";

const Certificate = crypto.Certificate;
console.log("typeof:", typeof Certificate);
console.log("static challenge length:", Certificate.exportChallenge("not-an-spkac").toString().length);
const instance = new (crypto as any).Certificate();
console.log("instance challenge length:", instance.exportChallenge("zz").toString().length);
