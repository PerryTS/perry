// R-ISET: the member read comes first in the program, the write through the
// summary later (the read is parked before the write exists).
const k: string = Object.keys(JSON.parse('{"isFrozen":1}'))[0];
function readIt(): any {
  return (Object.isFrozen as any).tag;
}
function writeIt(v: any) {
  const g: any = (Object as any)[k];
  g.tag = v;
}
writeIt(function () {
  return 4;
});
console.log(readIt()());
