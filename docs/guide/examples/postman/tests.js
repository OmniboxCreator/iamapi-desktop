pm.test('the customer is active', () => {
  pm.response.to.have.status(200);
  pm.expect(pm.response.json().active).to.be.true;
  pm.collectionVariables.set('customerId', pm.response.json().id);
});
