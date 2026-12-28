const set = (v) => { this.arrow = v; };
set(1);
const nested = () => () => this;
exports.sameNested = nested()() === exports;
