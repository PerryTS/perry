// A declared `bigint` is no proof: a comparison answers for the value it holds.
interface Row { inner: { amount: bigint } }
class Account {
  static start: any;
  balance: bigint;
  constructor(value: any) { this.balance = value; Account.start = value; }
  read(): bigint { return this.balance; }
  static first(): bigint { return Account.start; }
  get half(): bigint { return this.balance; }
}

const values: any[] = [
  1.1, -1.1, 0, 7, 5000000000, 2.5e-310, 1.0625000678168401, NaN,
  "abcde", "7", "", "a longer string", true, null, undefined, {}, [7], 7n, 0n, -(2n ** 80n),
];

for (const value of values) {
  const account = new Account(value);
  const other = new Account(7n);
  const row: Row = JSON.parse('{"inner":{"amount":0}}');
  row.inner.amount = value;
  console.log(
    typeof value,
    account.balance === other.balance, account.balance !== other.balance,
    account.balance == other.balance, account.balance != other.balance,
    account.balance < other.balance, account.balance <= other.balance,
    account.balance > other.balance, account.balance >= other.balance,
    other.balance < account.balance, account.balance === account.balance,
    account.read() === 0n, 0n < account.read(),
    Account.first() == 7n, account.half >= 7n, row.inner.amount === 0n, row.inner.amount < 1n,
  );
}
try {
  console.log(new Account(Symbol.iterator).balance < 1n);
} catch (error) {
  console.log((error as Error).name);
}
