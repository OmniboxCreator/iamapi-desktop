// bru.sendRequest, forme à rappel : réussite, puis refus du serveur.
const server = bru.getGlobalEnvVar("serveur");
await bru.sendRequest({ url: server + "/texte", method: "GET" }, function (err, res) {
  if (err) {
    console.error("Erreur :", err.message);
    return;
  }
  console.log("Réponse :", res.data);
});
await bru.sendRequest({ url: server + "/absent" }, (err, res) => {
  console.log("Refus :", err.name, err.message, err.status, res);
});
try {
  await bru.sendRequest({ url: server + "/absent" });
} catch (error) {
  console.log("Attrapée :", error.message);
}
const all = await Promise.all(["/jeton", "/texte"].map((path) => bru.sendRequest(server + path)));
console.log(all.map((one) => one.status));
