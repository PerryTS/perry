import {big, bigT, bigE} from "./fixtures/argc_mod3/big.mjs"; import * as ns from "./fixtures/argc_mod3/big.mjs";
const op = (x) => [x][Math.random() > 2 ? 1 : 0], log = (...a) => console.log(...a);
const A = (n) => Array.from({ length: n }, (_, i) => i + 1);
log("big direct", big(), big(...A(1)), big(...A(31)), big(...A(32)), big(...A(33)), big(...A(40)), big(...A(41)), big(...A(60)));
log("big value", op(big)(), op(big)(...A(32)), op(big)(...A(33)), op(big)(...A(45)), ns.big(...A(34)), op(ns).big(...A(2)), big.apply(null, A(50)), big.call(null, 1, 2), Reflect.apply(big, null, A(33)));
log("bigT", bigT(...A(40)), bigT(...A(35)), bigT(), op(bigT)(...A(40)), op(bigT)(...A(33)), bigT.apply(null, A(70)));
log("bigE", bigE(...A(40)), op(bigE)(...A(36)), bigE(1, 2));
function local(p0,p1,p2,p3,p4,p5,p6,p7,p8,p9,p10,p11,p12,p13,p14,p15,p16,p17,p18,p19,p20,p21,p22,p23,p24,p25,p26,p27,p28,p29,p30,p31,p32,p33,p34,p35,p36,p37,p38,p39) { return arguments.length; }
function localT(p0,p1,p2,p3,p4,p5,p6,p7,p8,p9,p10,p11,p12,p13,p14,p15,p16,p17,p18,p19,p20,p21,p22,p23,p24,p25,p26,p27,p28,p29,p30,p31,p32,p33,p34,p35,p36,p37,p38,p39) { return arguments.length + ":" + p31 + ":" + p32 + ":" + p39; }
log("local", local(), local(...A(32)), local(...A(33)), local(...A(40)), local(...A(41)), op(local)(...A(33)), op(local)(...A(40)), op(local)(...A(50)), local(1,2,3), localT(...A(40)), op(localT)(...A(40)), localT(...A(33)), localT(1), op(localT)(...A(45)));
log("local direct", local(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33), local(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42));
import dflt, { bigAlias, bigTAlias } from "./fixtures/argc_mod3/big.mjs"; import { reBig, reBigT, reAlias, reDefault, bigE as reE } from "./fixtures/argc_mod3/re.mjs"; import * as rns from "./fixtures/argc_mod3/re.mjs";
log("alias value", op(bigAlias)(...A(33)), op(bigAlias)(...A(40)), op(bigAlias)(), bigAlias(...A(36)), bigAlias(1), op(bigTAlias)(...A(40)), op(bigTAlias)(...A(45)), bigTAlias(...A(33)), bigAlias.apply(null, A(50)), bigAlias.call(null, 1, 2));
log("default", dflt(...A(40)), op(dflt)(...A(33)), op(dflt)(...A(41)), dflt(), reDefault(...A(40)), op(reDefault)(...A(35)), op(reDefault)(...A(50)));
log("reexport", reBig(...A(33)), op(reBig)(...A(40)), op(reBig)(...A(50)), op(reBig)(), reBigT(...A(40)), op(reBigT)(...A(34)), op(reAlias)(...A(37)), reE(...A(40)), op(rns).big(...A(35)), op(rns).bigAlias(...A(41)), op(rns).reDefault(...A(2)), rns.reBig.call(null, 1), op(rns.reBigT)(...A(60)));
