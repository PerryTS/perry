// Usage: native <name> <iterations> <seed>, as for kernels.c.
import { k1, k2, k3, k5, k6, k7, k8, k9 } from "./native.ts"

const kernels: Record<string, (count: number, seed: number) => number | bigint> = {
  k1_private: k1,
  k2_seq_u32: k2,
  k3_fnv64: k3,
  k5_row_field: k5,
  k6_crc32c_page: k6,
  k7_filter_sum: k7,
  k8_log_append: k8,
  k9_btree: k9,
}
const [name, count, seed] = process.argv.slice(2)
console.log(name + " " + count + " " + String(kernels[name](Number(count), Number(seed))))
