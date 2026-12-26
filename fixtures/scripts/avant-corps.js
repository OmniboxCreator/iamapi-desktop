// req.getBody et req.setBody, avec un corps JSON.
const body = req.getBody();
console.log("Nom :", body.nom);
console.log("Brut :", req.getBody({ raw: true }));

req.setBody({
  ...body,
  societe: bru.getFolderVar("societe"),
  demandeLe: new Date(0).toISOString(),
});
console.log("Nouveau :", req.getBody());
