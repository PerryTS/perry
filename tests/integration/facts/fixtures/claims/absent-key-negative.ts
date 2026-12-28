// Check mode of an absent read: the facts say no receiver class has the key
// on the instance or on its chain, and the read is the constant `undefined`.
// Sabotaged (`absentkey`: a key only stores after birth add is claimed
// absent): the store runs, the read would print `undefined`, and check mode
// finds the key on the receiver.
function add(this: any): void { this.late = 2; }
const o: any = { p: 1 };
add.call(o);
console.log(o.late);
