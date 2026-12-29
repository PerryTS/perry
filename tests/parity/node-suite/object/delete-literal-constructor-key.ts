// A key called `constructor` is an ordinary own key of an object literal: a
// delete on the literal leaves every other key and its value.
const show = (o: any) => {
  const seen: string[] = [];
  for (const k in o) seen.push(k);
  return Object.keys(o).join() + "|" + seen.join() + "|" + JSON.stringify(o);
};

const own: any = { A: 1, constructor: 7, C: 3 };
delete own.constructor;
console.log(own.A, own.C, own.constructor === Object, show(own));
own.C = 9;
own.constructor = 5;
console.log(own.A, own.C, own.constructor, show(own));

const first: any = { A: 1, constructor: 7, C: 3 };
delete first.A;
console.log(first.A, first.C, first.constructor, show(first));

const lead: any = { constructor: 7, B: 2, C: 3, D: 4 };
delete lead.constructor;
delete lead.C;
lead.E = 5;
console.log(lead.B, lead.C, lead.D, lead.E, show(lead));

const make = (i: number): any => ({ A: i, constructor: i + 1, C: i + 2 });
const one = make(1);
const two = make(10);
delete one.constructor;
console.log(one.C, two.C, two.constructor, show(one), show(two));

const method: any = { A: 1, constructor() { return 4; }, C: 3 };
console.log(method.constructor());
delete method.constructor;
console.log(method.C, typeof method.constructor);

const list: any[] = [{ A: 1, constructor: 2, C: 3 }, { A: 4, constructor: 5, C: 6 }];
delete list[1].constructor;
let sum = 0;
for (const x of list) sum += x.C;
console.log(sum, show(list[1]));

const text: any = { A: 1, toString: 7, C: 3 };
delete text.toString;
console.log(text.C, typeof text.toString, show(text));

const empty: any = { A: 1, "": 7, C: 3 };
delete empty[""];
console.log(empty.C, show(empty));

const long: any = {
  A: 1,
  a_key_whose_name_is_longer_than_sixty_four_characters_in_the_source_text: 7,
  C: 3,
};
delete long.a_key_whose_name_is_longer_than_sixty_four_characters_in_the_source_text;
console.log(long.A, long.C, show(long));
