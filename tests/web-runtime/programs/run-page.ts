console.log("ran");
const page = await fetch("index.html");
console.log(page.status, page.headers.get("content-type"));
