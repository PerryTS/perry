"use strict";
var __exportStar = (this && this.__exportStar) || function (m, e) { for (var p in m) if (p !== "default" && !Object.prototype.hasOwnProperty.call(e, p)) e[p] = m[p]; };
Object.defineProperty(exports, "__esModule", { value: true });
const os = require("node:os");
__exportStar(require("./other.cjs"), exports);
exports.eol = typeof os.EOL;
