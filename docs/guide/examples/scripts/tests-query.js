test('the list can be searched', () => {
  expect(res('items[0].name')).to.equal('Ada Martin')
  expect(res('items[*].id')).to.eql([42, 43])
  expect(res('items[?(@.active == true)].name')).to.eql(['Ada Martin'])
  expect(res('items[?].name', { id: 43 })).to.eql(['Bob Leroy'])
  expect(res('..city')).to.eql(['Lyon', 'Nantes'])
})
