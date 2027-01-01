const schema = {
  type: 'object',
  required: ['id', 'email'],
  properties: {
    id: { type: 'integer' },
    email: { type: 'string', format: 'email' },
  },
}

test('the customer has the expected shape', () => {
  expect(res.body).to.have.jsonSchema(schema)
  expect(res.body).to.have.jsonBody('address.city', 'Lyon')
})
