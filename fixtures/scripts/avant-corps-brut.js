// Un autre type de contenu : le corps est un texte.
req.setHeaders({ "Content-Type": "text/plain", "X-Api-Version": bru.getCollectionVar("version") });
req.setBody("nom=Ada");
console.log(typeof req.getBody(), req.getBody());
req.deleteHeaders(["X-Api-Version"]);
