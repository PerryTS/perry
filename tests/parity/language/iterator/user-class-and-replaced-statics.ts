// A user class named Iterator wins over the global's statics, and a replaced
// global static is what `typeof` sees.
function scoped() {
  class Iterator {
    static from() { return "user from"; }
    static concat() { return "user concat"; }
    static zip() { return "user zip"; }
    static zipKeyed() { return "user zipKeyed"; }
  }
  console.log(Iterator.from(), Iterator.concat(), Iterator.zip(), Iterator.zipKeyed());
  console.log(typeof Iterator.zip, typeof (Iterator as any).missing);
}
scoped();

const statics = Iterator as any;
console.log(typeof Iterator.from, typeof (Iterator as any).concat, typeof (Iterator as any).concat.call);
(Iterator as any).concat = null;
console.log(typeof (Iterator as any).concat, typeof statics.concat);
(Iterator as any).zip = 3;
console.log(typeof (Iterator as any).zip);
(Iterator as any).zip = () => "replaced";
console.log(typeof (Iterator as any).zip, (Iterator as any).zip());
