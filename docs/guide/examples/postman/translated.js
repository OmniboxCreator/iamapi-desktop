test('the customer is active', () => {
  expect(res.getStatus()).to.equal(200);
  expect(pmJson().active).to.be.true;
  bru.setCollectionVar('customerId', pmJson().id);
});
