// req : lire et modifier la requête avant l'envoi.
const url = req.getUrl();
console.log("Adresse :", url);
console.log("Chemin et paramètres :", req.getPath(), req.getQueryString());
console.log("Méthode et nom :", req.getMethod(), req.getName());

const env = bru.getEnvVar("environnement");
if (env === "recette") {
  req.setUrl("https://recette.exemple.test/clients");
} else {
  req.setUrl("https://exemple.test/clients");
}

if (bru.getVar("partiel")) {
  req.setMethod("PATCH");
}

req.setHeader("Authorization", "Bearer " + bru.getEnvVar("cle"));
req.setHeader("X-Societe", bru.getFolderVar("societeId"));
req.deleteHeader("X-Interne");
if (!req.getHeader("X-Correlation")) {
  req.setHeader("X-Correlation", `${bru.getRequestVar("source")}/${bru.getRequestVar("destination")}`);
}
console.log("En-têtes :", req.getHeaders());

const timeout = req.getTimeout();
console.log("Délai :", timeout);
if (timeout < 10000) {
  req.setTimeout(10000);
}
req.setMaxRedirects(0);
