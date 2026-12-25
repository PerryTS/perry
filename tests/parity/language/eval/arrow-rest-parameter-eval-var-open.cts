var x = "outside";
var probe1, probe2;
((
    _ = probe1 = function() { return x; },
    ...[__ = (eval("var x = \"inside\";"), probe2 = function() { return x; })]
  ) => {
})();
console.log(probe1() + ":" + probe2());
