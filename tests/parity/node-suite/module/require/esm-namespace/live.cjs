module.exports = { state: "first" };
module.exports.replace = () => { module.exports = { state: "second" }; };
