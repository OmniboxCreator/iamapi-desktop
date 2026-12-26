// res : statut, en-têtes, corps, durée, adresse.
console.log(res.status, res.getStatus(), res.statusText, res.getStatusText());
console.log(res.headers["content-type"], res.getHeader("X-Request-Id"), res.getHeader("absent") === undefined);
console.log(res.getHeaders());
console.log(res.body.nom, res.getBody().data.token, res.getBody().prix);
console.log(res.responseTime, res.getResponseTime(), res.getUrl());

const newToken = res.getHeader("x-request-id");
if (newToken) {
  bru.setEnvVar("access_token", newToken);
}
bru.setVar("clientId", res.body.id);
bru.setVar("retries", (bru.getVar("retries") || 0) + 1);
