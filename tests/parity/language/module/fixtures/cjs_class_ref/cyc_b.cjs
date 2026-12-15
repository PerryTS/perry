"use strict";
const ns = require("./cyc_a.cjs");
// The cycle: cyc_a has not stored exports.K yet when this body runs; the
// constructions run after it has.
exports.early = typeof ns;
exports.late = () => {
  const { K } = ns;
  return new K().k + new ns.K().k;
};
