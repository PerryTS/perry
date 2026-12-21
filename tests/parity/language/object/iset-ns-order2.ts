// R-ISET: the write through the summary comes first in the program, the
// member read is added later (the other insertion order).
const k: string = Object.keys(JSON.parse('{"isSealed":1}'))[0];
function writeIt(v: any) {
  const g: any = (Object as any)[k];
  g.tag = v;
}
writeIt(function () {
  return 9;
});
function readIt(): any {
  return (Object.isSealed as any).tag;
}
console.log(readIt()());
