// In a program that gives an array its own iterator, a spread uses that
// iterator, and still copies the arrays that have none.
const show = (label: string, ...values: any[]): void => console.log(label, JSON.stringify(values));
const own: any = [1, 2];
own[Symbol.iterator] = function* () {
  yield "own";
};
const plain: any[] = [1, 2, 3];
show("literal", [...own], [...own, 9], [...plain, 9], [...plain, ...own]);
const list: any[] = [0];
show("push", list.push(...own), list.push(...plain), list);
export {};
