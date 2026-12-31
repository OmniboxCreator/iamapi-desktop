const base = bru.getEnvVar('baseUrl')

const answer = await bru.sendRequest({
  url: `${base}/token`,
  method: 'POST',
  data: { key: bru.getSecretVar('apiKey') },
})

bru.setVar('token', answer.data.access_token)
req.setHeader('Authorization', `Bearer ${answer.data.access_token}`)
