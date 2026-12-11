// A WeakMap / WeakSet created before its family is observed by name: its
// inherited Object.prototype members resolve through a computed key.
const key = (s: string) => s.split('').join('');
const wm = new WeakMap();
console.log(typeof wm[key('hasOwnProperty')], typeof wm[key('valueOf')], wm[key('__proto__')] === Object.getPrototypeOf(wm));
const ws = new WeakSet();
console.log(typeof ws[key('isPrototypeOf')], ws[key('constructor')] === WeakSet, ws[key('__proto__')] === WeakSet.prototype);
