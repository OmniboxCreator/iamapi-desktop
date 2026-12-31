// En-têtes reçus, un élément par ligne et sous leur nom d’origine. Avec un nom, le dernier de ce nom, comme dans Postman.
const pmHeaders = (name) => {
  const rows = res.getHeaders({ raw: true });
  const split = ([key, value]) => [value].flat().map((one) => ({ key, value: one }));
  const all = Array.isArray(rows) ? rows : Object.entries(rows).flatMap(split);
  const isNamed = (one) => one.key.toLowerCase() === String(name).toLowerCase();
  return name === undefined ? all : all.filter(isNamed).at(-1);
};
