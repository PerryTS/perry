class A { #x = 5; #inc(n: number): number { return this.#x + n; } get #g(): number { return this.#x * 3; } run(n: number): number { return this.#inc(n) + this.#g; } static has(o: any): boolean { return #x in o; } static hasM(o: any): boolean { return #inc in o; } static hasG(o: any): boolean { return #g in o; } }
const a: any = new A(), p: any = A.prototype;
console.log(a.run(1), A.has(a), A.hasM(a), A.hasG(a), A.has(p), A.hasM(p), A.hasG(p));
try { console.log(p.run(1)); } catch (e: any) { console.log(e.name, e instanceof TypeError); }
