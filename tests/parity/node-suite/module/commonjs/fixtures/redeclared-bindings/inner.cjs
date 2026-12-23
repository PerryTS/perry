function g() { var __dirname = typeof __dirname !== "undefined" ? __dirname : "inner"; return __dirname; }
console.log(g());
function h() { return typeof __filename; var __filename; }
console.log(h());
for (var __dirname of [1, 2]) ;
console.log(__dirname);
