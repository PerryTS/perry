var s = { x: { y: 5 }, z: 6, w: [7, [8]] }; const { x: { y }, z: zz = 1, w: [p, [q = 9]], ...rest } = s;
class K { static make() { return [y, zz, p, q, Object.keys(rest).length].join() } }
module.exports = K;
