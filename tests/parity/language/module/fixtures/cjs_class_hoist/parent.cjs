var a = 4; class P { static v() { return a } }
class K extends P { static make() { return super.v() } }
module.exports = K;
