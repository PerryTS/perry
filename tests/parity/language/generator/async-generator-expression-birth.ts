// An async generator function EXPRESSION is born with the own slots its info
// names (GENSEGV1).
const ag = async function* (): AsyncGenerator<number> { yield 7; };
const agn = async function* named(): AsyncGenerator<number> { yield 8; };
const mk = () => async function* (): AsyncGenerator<number> { yield 9; };
async function main(): Promise<void> {
  console.log(String((await ag().next()).value));
  console.log(String((await agn().next()).value), agn.name);
  console.log(String((await mk()().next()).value));
  const it = ag();
  console.log(Object.getPrototypeOf(it) === ag.prototype, Object.prototype.hasOwnProperty.call(ag, "prototype"));
  const out: number[] = [];
  for await (const v of (async function* () { yield 1; yield 2; })()) out.push(v);
  console.log(out.join(","));
}
main();
