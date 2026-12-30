// sizes: 500 5000
// operation: one query parsed and written
import qs from "qs";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const o: any = qs.parse(`user[name]=alice${r}&user[roles][]=admin&user[roles][]=dev&filter[age][gte]=18&page[size]=10&q=hello%20world&tags[0]=a&tags[1]=b`);
  sum += o.user.name.length + o.user.roles.length + o.tags.length + qs.stringify(o).length;
}
console.log(sum);
