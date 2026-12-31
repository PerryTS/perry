export function exported() { return [arguments[0], arguments[1], arguments.length]; }
export function exportedThis() { return [this, arguments[0], arguments[1], arguments.length]; }
export const pick = function () { return arguments.length > 1 && arguments[1] !== undefined ? arguments[0][arguments[1]] : arguments[0]; };
