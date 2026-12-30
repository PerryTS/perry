// sizes: 100 1000
// operation: one text checked in five ways, 10 per unit
import validator from "validator";
const N = Number(process.argv[2] ?? 1);
const values = ["alice@example.com", "bob.smith+tag@sub.example.co.uk", "not-an-email", "https://example.com/path?q=1#frag", "ftp://files.example.org/a.txt", "192.168.1.1", "2001:db8::ff00:42:8329", "550e8400-e29b-41d4-a716-446655440000", "2024-03-15T10:20:30Z", "2024-13-45"];
let sum = 0;
for (let r = 0; r < N; r++) {
  for (const s of values) sum += +validator.isEmail(s) + +validator.isURL(s) + +validator.isIP(s) + +validator.isUUID(s) + +validator.isISO8601(s);
}
console.log(sum);
