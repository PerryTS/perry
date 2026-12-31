// `toString` of what a text the compiler does not see made, and of the text itself.
const tail = "//" + process.argv.length;
const f = new Function("a", "b", "return 1\n" + tail);
console.log(f.toString() === `function anonymous(a,b\n) {\nreturn 1\n${tail}\n}`, f.name, f.length);
const texts = new Function(`function  foo ( a ) { /* c */ } const get = (o) => Object.getOwnPropertyDescriptor(o, "x").get;
  class  A { static  m ( ) { } get  g () { return 1 } }
  return [foo, (a) => a+1, { m ( ) { } }.m, get({ get x () { return 1 } }), () => "é😀", class  B { #a = 1 }, A.m,
    Object.getOwnPropertyDescriptor(A.prototype, "g").get].map(String) ${tail}`);
console.log(texts());
console.log(String((0, eval)("(function  q( x) {})" + tail)));
