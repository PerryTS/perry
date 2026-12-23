// `Response.json(data)` stringified `data` with the plain-object type hint, so
// an array body became `{}`: `Response.json([{ a: 1 }])` sent `{}`, and a test
// that stubs `fetch` with an array payload read an empty object back.
async function main(): Promise<void> {
  console.log("array  :", await Response.json([{ a: 1 }, 2, "x"]).text());
  console.log("nested :", await Response.json({ list: [1, 2] }).text());
  console.log("empty  :", await Response.json([]).text());
  console.log("parsed :", JSON.stringify(await Response.json([3, 4]).json()));
  console.log("number :", await Response.json(5).text());
  console.log("null   :", await Response.json(null).text());
  console.log("string :", await Response.json("a").text(), await Response.json("a longer string").text());
  console.log("toJSON :", await Response.json({ toJSON: () => [1] }).text());
  for (const data of [undefined, () => 1, Symbol("s"), { toJSON: () => undefined }, 1n] as any[]) {
    try {
      console.log("sent   :", await Response.json(data).text());
    } catch (error: any) {
      console.log("thrown :", error.name, error.message);
    }
  }
}
main();
