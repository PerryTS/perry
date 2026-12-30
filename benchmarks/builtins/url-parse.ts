// sizes: 30000 250000
// operation: one URL parsed and three parts read
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let i = 0; i < N; i++) { const u = new URL(`https://example.com:8080/items/${i}?page=2&size=10#top`); sum += u.pathname.length + u.host.length + u.search.length; }
console.log(sum);
