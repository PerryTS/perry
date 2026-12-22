// R-TA-STORE-LANE in the PutValue form: plain-JS stores (fixtures/ta_store_lane_shapes.js).
import { copyLike, chains, edges } from "./fixtures/ta_store_lane_shapes.js";
for (const mode of [1, 3, 4]) {
  console.log(copyLike(mode, false));
  console.log(copyLike(mode, true));
}
console.log(chains());
console.log(edges());
