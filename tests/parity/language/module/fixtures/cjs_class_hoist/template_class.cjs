const t = `
class Fake { m() { return 1 } }
const nothing = 1;
`; class Real {}
module.exports = { make() { return t + Real.name } };
