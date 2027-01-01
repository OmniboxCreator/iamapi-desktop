const address = bru.interpolate('{{baseUrl}}/echo')

await bru.sendRequest(address)
