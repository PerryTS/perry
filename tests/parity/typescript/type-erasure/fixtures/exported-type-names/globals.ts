interface Error { extra: number }
type Map = { k: number };
interface Set { s: number }
export default Error;
export { Map, Set as Mine };
export const failure: Error = { extra: 5 };
