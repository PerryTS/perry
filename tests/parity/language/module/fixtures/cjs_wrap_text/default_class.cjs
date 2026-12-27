const quote = 2;
module.exports = class { static make() { return [/[}'"`]/.source, `${`}`}{`, quote] } };
