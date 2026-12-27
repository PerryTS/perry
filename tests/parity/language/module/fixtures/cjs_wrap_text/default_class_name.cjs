const all = new Map([[1, 2]]);
module.exports = class Map { static make() { return [Map.name, all.size, new Set(all.keys()).size] } };
module.exports.other = () => new Map([[3, 4]]).get(3);
