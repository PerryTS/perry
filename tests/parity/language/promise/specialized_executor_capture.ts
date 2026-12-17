function wrap<T>(p: Promise<T>): Promise<T> {
  return new Promise<T>(resolve => {
    p.then(value => { console.log("called"); resolve(value); });
  });
}
wrap<boolean>(Promise.resolve(true));
