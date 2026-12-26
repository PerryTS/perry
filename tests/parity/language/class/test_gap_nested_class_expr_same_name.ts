export class Scanner {
  static Scanner = class Scanner {
    readonly string: string;
    pos = 0;
    constructor(string: string) { this.string = string; }
    isEos(): boolean { return this.pos >= this.string.length; }
  };
  private _scanner: InstanceType<typeof Scanner.Scanner> | null = null;
  scanSetup(s: string): void { this._scanner = new Scanner.Scanner(s); }
  done(): boolean { return this._scanner!.isEos(); }
}
const s = new Scanner();
s.scanSetup("ab");
console.log("eos", s.done());
const inner: any = new Scanner.Scanner("");
console.log("typeof", typeof inner.isEos, inner.isEos());
