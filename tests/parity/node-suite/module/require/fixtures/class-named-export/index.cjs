"use strict";
const code_1 = require("./code.cjs");
const func_1 = require("./func.cjs");
const scope_1 = require("./scope.cjs");
module.exports = function(){
  return "Name=" + typeof code_1.Name
    + " Make=" + typeof func_1.Make
    + " kind=" + String(scope_1.varKinds.const)
    + " made=" + scope_1.made.tag;
};
