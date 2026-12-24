"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.Name = void 0;
exports.IDENTIFIER = /^[a-z]+$/i;
class Name { constructor(s){ if(!exports.IDENTIFIER.test(s)) throw new Error("bad"); this.str = s; } }
exports.Name = Name;
