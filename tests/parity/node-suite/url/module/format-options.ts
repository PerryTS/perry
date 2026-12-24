import * as url from "node:url";

const full = new URL("http://user:pw@é.com:8080/a?b=1#c");
const options: any[] = [
  undefined,
  {},
  { fragment: false },
  { search: false },
  { auth: false },
  { unicode: true },
  { fragment: false, auth: false, unicode: true },
  { fragment: false, search: false, auth: false },
  { fragment: undefined, auth: null },
  { fragment: 0, search: "", auth: "yes", unicode: 1 },
];
for (const option of options) {
  console.log(JSON.stringify(option), url.format(full, option));
}
for (const href of ["http://u@x.test/", "file:///a?b#c", "mailto:a@b.c?d#e", "http://[::1]/#"]) {
  console.log(url.format(new URL(href), { auth: false, fragment: false, unicode: true }));
}
