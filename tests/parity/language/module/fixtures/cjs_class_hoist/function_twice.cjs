function rd() { return 'first' }
function rd() { return 'second' }
class K { static make() { return rd() } }
module.exports = K;
