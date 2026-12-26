// Demander un jeton avant d'envoyer, comme dans l'enchaînement de requêtes de la documentation.
const response = await bru.sendRequest({
  method: "POST",
  url: bru.getGlobalEnvVar("serveur") + "/jeton",
  headers: { "Content-Type": "application/json" },
  data: { client: bru.getEnvVar("cle") },
});
console.log(response.status, response.statusText, response.data);
bru.setEnvVar("jeton", response.data.access_token);
bru.setVar("expire", response.data.expires_in);
req.setHeader("Authorization", `Bearer ${response.data.access_token}`);
