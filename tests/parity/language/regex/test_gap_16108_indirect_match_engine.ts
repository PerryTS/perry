// #16108: with no regex token in the program, String.prototype.match/search
// reached through a run-time key, `.call` or `super` still match.
const k = ['ma', 'tch'].join('');
const f = (String.prototype as any)[k];
console.log(JSON.stringify(f.call('xa', 'a')));
const s = (String.prototype as any)[['sea', 'rch'].join('')];
console.log(s.call('xa', 'a'));
class S extends String { m(p: any) { return super.match(p); } n() { return super.search('a'); } }
console.log(JSON.stringify(new S('xa').m('a')), new S('xa').n());
