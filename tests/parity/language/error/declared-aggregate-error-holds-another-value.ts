// A declared `AggregateError` is no proof: `.errors` is an ordinary read.
class Failure extends AggregateError {}
class Report {
  cause: AggregateError;
  constructor(value: any) { this.cause = value; }
}

const values: any[] = [
  1.1, -1.1, 7, 5000000000, 2.5e-310, 1.0625000678168401, "abcde", "", "a longer string",
  true, null, undefined, 7n, {}, [7], { errors: 1.1 }, { errors: "abcde" }, { errors: null },
  { errors: [1, 2] }, new Error("plain"), new AggregateError([1, "two"], "both"), new Failure([3]),
];

const show = (label: string, read: () => unknown) => {
  try {
    console.log(label, read());
  } catch (error) {
    console.log(label, (error as Error).name);
  }
};

for (const value of values) {
  const report = new Report(value);
  show("errors", () => report.cause.errors);
  show("length", () => report.cause.errors.length);
  show("first", () => report.cause.errors[0]);
  show("any", () => value.errors.length);
}
