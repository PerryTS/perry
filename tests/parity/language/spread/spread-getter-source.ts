// A spread reads an element that has a getter once, in its turn, and never
// copies the slot behind it.
const show = (label: string, ...values: any[]): void => console.log(label, JSON.stringify(values));
let reads = 0;
const source: any = [1, 2, 3];
source.__defineGetter__(1, () => `read ${++reads}`);
const plain: any[] = [1, 2, 3];
show("literal", [...source], [...source, 9], [...plain, ...source], reads);
// `push` ends the iteration before it writes, so the getter sees the old length.
const list: any[] = [0];
const readsList: any = [1, 2, 3];
readsList.__defineGetter__(2, () => `length ${list.length}`);
show("push", list.push(...readsList), list.push(...plain), list);
export {};
