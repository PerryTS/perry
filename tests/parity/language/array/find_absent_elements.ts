// find, findIndex, findLast and findLastIndex visit every index below
// `length`: the callback gets `undefined` for a hole of an array and for an
// index that an array-like lacks.
const absent = (v: any) => v === undefined;

const grown: any = [1];
grown.length = 3;
console.log(grown.findIndex((v: any) => v === undefined), grown.findLastIndex((v: any) => v === undefined));

const far: any = [1];
far[4] = 5;
console.log(far.findIndex((v: any) => v === undefined), far.findLastIndex(absent));

const deleted = [1, 2, 3];
delete deleted[1];
console.log(deleted.findIndex((v) => v === undefined), new Array(2).findIndex(absent));

const like: any = { length: 3, 0: 1, 2: 3 };
const invoke: any = Reflect.apply;
console.log(
  Array.prototype.findIndex.call(like, (v: any) => v === undefined),
  invoke(Array.prototype.findLastIndex, like, [(v: any) => v === undefined]),
);

let seen = "";
const note = (v: any, i: number) => {
  seen += i + (v === undefined ? "u " : "v ");
  return false;
};
Array.prototype.find.call(like, note);
grown.find(note);
Array.prototype.findLast.call(like, note);
grown.findLast(note);
console.log(seen);

// Methods that test for the property skip the same indices.
seen = "";
Array.prototype.forEach.call(like, note);
grown.forEach(note);
console.log(seen);
