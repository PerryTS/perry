// A field declared `string` can hold any value of a parsed text. A string
// method, `<` and an environment name go by the value.
class Held {
  text: string;
  constructor(value: any) {
    this.text = value;
  }
  calls(): (() => unknown)[] {
    return [
      () => this.text.toWellFormed(),
      () => this.text.isWellFormed(),
      () => this.text.link("x"),
      () => this.text.big(),
      () => this.text.fontcolor("x"),
      () => this.text.toUpperCase(1 as never),
      () => this.text.trim(1 as never),
      () => this.text.normalize("NFC", 1 as never),
      () => this.text.localeCompare("b", "en"),
      () => this.text.toLocaleUpperCase("en"),
      () => "abc".anchor(this.text),
      () => "abc".padStart(20, this.text),
      () => "abc".localeCompare(this.text),
      () => this.text >= this.text,
      () => this.text > this.text,
      () => this.text < "b",
      () => "b" <= this.text,
      () => process.env[this.text],
      () => {
        process.env[this.text] = "set";
        return process.env[this.text];
      },
      () => {
        delete process.env[this.text];
        return process.env[this.text];
      },
      () => {
        process.stdin.removeListener(this.text, () => {});
        return "removed";
      },
    ];
  }
}

const values = JSON.parse('{"v":[{"k":1},[1,2],7,2.5e-310,true,null,"abcde","a longer text"]}').v;
for (const value of [...values, () => 1, new Map([["a", 1]])]) {
  const kind = Array.isArray(value) ? "array" : typeof value;
  new Held(value).calls().forEach((call, i) => {
    let result: string;
    try {
      result = String(call());
    } catch (error) {
      result = (error as Error).constructor.name;
    }
    console.log(kind, i, result);
  });
}

const symbol = Symbol("name") as unknown as string;
console.log(process.env[symbol]);
try {
  process.env[symbol] = "set";
} catch (error) {
  console.log((error as Error).constructor.name);
}
process.exit(0);
