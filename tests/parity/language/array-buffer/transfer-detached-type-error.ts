// transfer and transferToFixedLength on a detached buffer throw a real
// TypeError, each naming its own method.
function show(label: string, fn: () => unknown) {
  try {
    fn();
    console.log(label, "ok");
  } catch (e: any) {
    console.log(label, e instanceof TypeError, Object.getPrototypeOf(e) === TypeError.prototype, e.name, e.message);
  }
}
const ab = new ArrayBuffer(4);
ab.transfer();
show("transfer:", () => ab.transfer());
show("transferToFixedLength:", () => ab.transferToFixedLength());
