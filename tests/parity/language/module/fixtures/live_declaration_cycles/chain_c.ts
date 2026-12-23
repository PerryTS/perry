// @ts-nocheck
import dh, { f, g, h, N } from "./chain_mid.ts";
import * as M from "./chain_mid.ts";
const all = () => [typeof f, typeof g, typeof h, typeof dh, typeof N.f, typeof N.h, typeof M.f, typeof M.g, typeof M.default].join(",");
let kept: any;
try { kept = g; console.log("c top", all(), f(), g(), h(), dh(), N.f(), M.g(), f === g, g === N.f); } catch (e: any) { console.log("c top threw", e.constructor.name, e.message); }
setTimeout(() => console.log("c late", all(), f(), g(), N.f(), kept === g, typeof kept === "function" ? kept() : "?"), 0);
