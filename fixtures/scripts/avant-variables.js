// Variables de chaque portée : lire, écrire, tester, supprimer.
console.log("Environnement :", bru.getEnvName(), "| collection :", bru.getCollectionName());
console.log(bru.getEnvVar("base"), bru.getEnvVar("limite"), bru.getEnvVar("absente") === undefined);
console.log(bru.hasEnvVar("cle"), bru.hasEnvVar("absente"), bru.hasVar("essais"), bru.hasCollectionVar("hote"));
bru.setEnvVar("access_token", "eyJ0eXAi");
bru.setEnvVar("limite", 100);
bru.deleteEnvVar("environnement");
console.log("Toutes :", bru.getAllEnvVars());

bru.setVar("essais", bru.getVar("essais") + 1);
bru.setVar("panier", { articles: [1, 2], total: 9.9 });
console.log(bru.getVar("essais"), bru.getVar("panier").articles.length);
bru.deleteVar("partiel");
console.log(bru.getAllVars());

bru.setCollectionVar("version", "3");
bru.deleteCollectionVar("hote");
console.log(bru.getCollectionVar("version"), bru.hasCollectionVar("hote"), bru.getAllCollectionVars());

bru.setGlobalEnvVar("region", "eu-west-3");
console.log(bru.getGlobalEnvVar("region"), bru.hasGlobalEnvVar("rien"));
