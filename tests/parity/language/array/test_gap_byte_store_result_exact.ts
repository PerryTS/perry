// The value of `bytes[i] = v` is `v`, not the int32 chain that computed it:
// a sum past int32 and a -0 product keep their Number when the result is used.
const show = (tag: string, v: number): void => console.log(tag, Object.is(v, -0) ? "-0" : String(v));
const u8 = new Uint8Array(4);
const buf = Buffer.alloc(4);
function sum(a: number, b: number): void {
  const x = a | 0, y = b | 0;
  const r = (u8[0] = x + y);
  const s = (buf[0] = x + y);
  show("sum", r); show("buf sum", s); show("stored", u8[0]); show("buf stored", buf[0]);
  show("diff", (u8[1] = x - y));
}
function zero(a: number): void {
  const x = a & 15;
  show("negzero", (u8[2] = x * -1));
  show("buf negzero", (buf[2] = x * -1));
}
function small(a: number): void { show("small", (u8[3] = (a & 255) + 1)); show("small stored", u8[3]); }
sum(2147483647, 5);
sum(-2147483648, -2147483648);
zero(0);
small(511);
