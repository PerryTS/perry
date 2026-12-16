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
}
main();
