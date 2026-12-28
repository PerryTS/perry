interface Inner { n: number }
type Pair = [Inner, Inner];
export { Inner, Pair, Inner as Renamed };
export const pair: Pair = [{ n: 1 }, { n: 2 }];
