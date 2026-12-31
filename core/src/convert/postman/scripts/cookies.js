// Cookies de la requête, chacun avec son nom sous `name`, comme dans Postman. Avec un nom, celui-là seul.
const pmCookies = (name) => {
  const all = bru.cookies.all().map((one) => ({ ...one, name: one.key }));
  return name === undefined ? all : all.find((one) => one.name === String(name));
};
