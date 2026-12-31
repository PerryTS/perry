// The npm original with its own addon: sync, promise and callback forms, and errors.
import bcrypt from "bcrypt";
const salt = "$2b$04$abcdefghijklmnopqrstuu";
let same = 0;
for (let i = 0; i < 100; i++) same += bcrypt.hashSync("p" + i, salt).length === 60;
console.log(same);
const hs = await Promise.all(Array.from({ length: 100 }, (_, i) => bcrypt.hash("p" + i, salt)));
console.log(
  new Set(hs).size,
  hs[7],
  (await Promise.all(hs.map((h, i) => bcrypt.compare("p" + i, h)))).every(Boolean),
);
console.log(
  bcrypt.hashSync(Buffer.from("pÿ€"), salt),
  bcrypt.hashSync("pÿ€", "$2a$04$abcdefghijklmnopqrstuu"),
);
for (const f of [
  () => bcrypt.hashSync("pw", "bad"),
  () => bcrypt.hashSync(3, 4),
  () => bcrypt.compareSync("a"),
  () => bcrypt.genSaltSync("x"),
  () => bcrypt.getRounds("zz"),
  () => bcrypt.getRounds(3),
])
  try {
    console.log(f());
  } catch (e) {
    console.log(e.name, e.message);
  }
for (const f of [() => bcrypt.hash("pw", "bad"), () => bcrypt.hash("pw"), () => bcrypt.compare("a")])
  try {
    console.log(await f());
  } catch (e) {
    console.log(e.name, e.message);
  }
bcrypt.compare("p7", hs[7], (e, r) => {
  console.log("cb", e, r);
  bcrypt.genSalt(4, (e, s) => console.log("salt", e, s.length));
});
