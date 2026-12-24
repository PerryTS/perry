// A CommonJS file hands on exports whose names it does not write, and an
// import Perry adds to it must not take one of them.
// @ts-nocheck
import { _req_0, _req_1, _lazyreq_0 } from "./fixtures/reexport.cjs";
import { _req_0 as second } from "./fixtures/reexport2.cjs";
import { _req_0 as third, eol } from "./fixtures/star.cjs";
console.log(_req_0, _req_1, _lazyreq_0, second, third, eol);
