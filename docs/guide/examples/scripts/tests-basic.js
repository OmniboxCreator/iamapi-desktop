test('the customer is active', () => {
  expect(res.status).to.equal(200)
  expect(res.body.active).to.be.true
  expect(res.body.tags).to.include('vip')
  expect(res.getHeader('Content-Type')).to.match(/json/)
})
