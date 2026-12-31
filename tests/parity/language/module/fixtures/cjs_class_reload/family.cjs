class Base {} 
class K extends Base { static n = 1; }
exports.K = K; exports.make = () => new K();
