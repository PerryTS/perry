function mk(n) {
const loc = { v: n };
class N { static make() { return loc.v } }
return N;
}
module.exports = mk('nested');
