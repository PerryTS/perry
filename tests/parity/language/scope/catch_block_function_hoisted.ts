// A function declared in a catch block is callable from the start of it.
const inFunction = () => {
  try {
    throw 1;
  } catch {
    return g();
    function g() {
      return "g";
    }
  }
};
console.log(inFunction());
const withParam = () => {
  try {
    throw { a: 1, b: [2] };
  } catch ({ a, b: [c] }: any) {
    const before = h();
    function h() {
      return a + c;
    }
    return before + h();
  }
};
console.log(withParam());
const capturedParam = () => {
  try {
    throw 7;
  } catch (e: any) {
    e = e + 1;
    const r = read();
    var kept = e;
    function read() {
      return e;
    }
    return [r, kept];
  }
};
console.log(capturedParam().join());
try {
  throw 1;
} catch (e: any) {
  console.log(top(), typeof top);
  function top() {
    return "top" + e;
  }
}
