function make(k: string) { class A { 
  a(): any { return k; }
  static st(o: any) { return k + o.a() + k; }
  static s2(o: any) { return o.a(); }
  static s3(o: any) { return "" + this.name + k + o.a(); } }
  return A as any; }
const A = make("a"), B = make("b"), a = new A(), b = new B();
console.log(B.st(a), A.st(b), B.s2(a), B.s3(a), B.st(b)); const s = B.st; console.log(s(a), s.call(A, a));
console.log(s.call(b, a), s.call(a, b), A.st.call(b, b), A.st.call(a, a), B.s2.call(b, a), s.call({}, a));

