const first = this;
module.exports = { replaced: true, first: first === exports, late: () => this === first };
this.lost = 1;
