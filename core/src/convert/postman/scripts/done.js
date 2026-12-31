// pm.test(nom, (done) => …) : le test finit quand `done` est appelé, en échec avec une erreur. Sans paramètre, la fonction reste telle quelle.
const pmDone = (run) => !run?.length ? run : () => new Promise((resolve, reject) => {
  const done = (error) => (error ? reject(error instanceof Error ? error : new Error(String(error))) : resolve());
  Promise.resolve(run(done)).catch(reject);
});
