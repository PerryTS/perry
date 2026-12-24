// #15623: hasOwnProperty called as a method of the node:constants module
// object answers like Node instead of throwing "is not supported".
// graceful-fs calls constants.hasOwnProperty('O_SYMLINK') at load.
import constants from "node:constants";
console.log(constants.hasOwnProperty("O_RDONLY"),
  Object.prototype.hasOwnProperty.call(constants, "O_RDONLY"),
  constants.hasOwnProperty("NOT_A_CONSTANT"),
  typeof constants.hasOwnProperty);
