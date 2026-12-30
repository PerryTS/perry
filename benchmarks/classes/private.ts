// sizes: 2000 12000
// operation: one method call with private fields, 1000 per unit
const N = Number(process.argv[2] ?? 1);
class Account {
  #balance = 0; #log: number[] = [];
  static #count = 0;
  constructor() { Account.#count++; }
  #check(n: number) { return n >= 0; }
  deposit(n: number) { if (this.#check(n)) { this.#balance += n; if (this.#log.length < 4) this.#log.push(n); } return this; }
  get balance() { return this.#balance; }
  static get count() { return Account.#count; }
}
let sum = 0;
for (let r = 0; r < N; r++) {
  const a = new Account();
  for (let i = 0; i < 1000; i++) a.deposit(i);
  sum += a.balance;
}
console.log(sum, Account.count);
