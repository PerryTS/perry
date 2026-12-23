// A "%" that no two hex digits follow stays as it is, whatever follows it.
const show = (text: string) => {
  const params = new URLSearchParams(text);
  console.log(JSON.stringify([...params]), params.toString());
};
for (const text of ["a=100%日圓", "a=%4é", "a=%4\ufffd", "a=%é", "a=%", "a=%4", "a=%zz", "%日=1", "a=%+1", "a=50%😀&b=2"]) show(text);
console.log(new URLSearchParams("?pw=100%日圓").get("pw"));
