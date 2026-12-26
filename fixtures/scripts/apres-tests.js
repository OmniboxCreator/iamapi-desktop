// test et expect, avec les assertions que la documentation montre.
test("statut 201", () => {
  expect(res.getStatus()).to.equal(201);
  expect(res.statusText).to.equal("Created");
});
test("type JSON", function () {
  expect(res.getHeader("content-type")).to.include("application/json");
  expect(res.getHeaders()).to.have.property("x-request-id");
  expect(res.getBody()).to.be.json;
});
test("corps", () => {
  const data = res.getBody();
  expect(data).to.be.an("object").that.has.all.keys("id", "nom", "roles", "data", "status", "prix");
  expect(data.roles).to.be.an("array").that.includes("dev").and.has.lengthOf(2);
  expect(data).to.have.nested.property("data.token", "tok_abc");
  expect(data.nom).to.match(/^A/);
  expect(data.data.user).to.be.null;
});
test("rapide", () => {
  expect(res.getResponseTime()).to.be.lessThan(1000);
});
test("asynchrone", async () => {
  await bru.sleep(5);
  expect(true).to.equal(true);
});
