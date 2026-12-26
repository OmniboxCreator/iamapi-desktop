// Fichier JavaScript partagé, comme dans « Creating a JS File ».
const { formatDate, bearer } = require("./communs/utils.js");
bru.setEnvVar("jour", formatDate(0));
req.setHeader("Authorization", bearer(bru.getEnvVar("cle")));
console.log(bru.getEnvVar("jour"), require("./communs/utils") !== undefined);
