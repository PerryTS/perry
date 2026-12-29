(function (root, factory) {
  if (typeof define === "function" && define.amd) define(["exports"], factory);
  else if (typeof exports === "object" && typeof exports.nodeName !== "string") factory(exports, root);
  else factory((root.umd = {}), root);
})(this, function (e, root) { e.umd = 1; e.rootIsExports = root === e; });
