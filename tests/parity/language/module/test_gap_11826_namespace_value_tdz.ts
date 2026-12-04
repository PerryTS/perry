// #11826: taking a module's namespace as a value evaluates nothing. In the
// cycle, cycle_b holds cycle_a's namespace before cycle_a's body ran: a read
// then throws the binding's ReferenceError, and the same object reads the
// values once cycle_a's body has run.
import * as nsA from "./fixtures/ns_populate_11826/cycle_a.ts";

console.log("main", nsA.LA, nsA.CA);
