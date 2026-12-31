// bru.sendRequest : formulaire, cookies répétés, statut en erreur, serveur muet.
const base = bru.getGlobalEnvVar("serveur");
const cookies = await bru.sendRequest(`${base}/cookies`);
console.log(cookies.headers["set-cookie"]);
const axios = require("axios");
const again = await axios.get(`${base}/cookies`);
console.log(again.headers["set-cookie"], again.data);
const form = await bru.sendRequest({
  url: `${base}/echo`, method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, data: { grant_type: "client_credentials", scope: "a b" },
});
console.log(form.data);
const json = await bru.sendRequest({ url: `${base}/echo`, method: "POST", data: { a: 1 } });
console.log(json.data);
try {
  await bru.sendRequest(`${base}/absent`);
} catch (error) {
  console.log(error.message);
}
try {
  await bru.sendRequest("http://127.0.0.1:9/");
} catch (error) {
  console.log(error.code);
}
