// A getter in an argument runs after the accessor was read: it changes the next call only.
const answers = (view: DataView, name: string, value: number) => ({
  get value() { (view as any)[name] = () => "replaced"; return value; },
});
const get = (view: DataView, at: { value: number }) => view.getInt8(at.value);
const getWide = (view: DataView, at: { value: number }) => view.getFloat64(at.value, true);
const set = (view: DataView, at: { value: number }) => view.setInt8(0, at.value);

const view = new DataView(new ArrayBuffer(16));
console.log(get(view, answers(view, "getInt8", 1)), view.getInt8(1));
console.log(getWide(view, answers(view, "getFloat64", 0)), view.getFloat64(0));
console.log(set(view, answers(view, "setInt8", 7)), view.getUint8(0), view.setInt8(0, 9));
