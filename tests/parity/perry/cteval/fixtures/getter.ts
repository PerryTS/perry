// A getter with an effect: run once by this init, again by each later read.
export const log: string[] = [];
export const box = {
  get value() {
    log.push("read");
    return log.length;
  },
};
export const first = box.value;
