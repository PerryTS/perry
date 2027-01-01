const before = "é…😀";
class First { text() { return "é……😀"; } }
function between() { return "ü"; }
class Second extends First { /* 語 */ more() { return this.text() + "語"; } }
function last() { return require("./leaf.cjs").name; }
module.exports = { before, First, between, Second, last };
