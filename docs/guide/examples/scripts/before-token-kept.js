const now = Date.now()

if (!bru.hasVar('token') || bru.getVar('tokenEnd') <= now) {
  const base = bru.getEnvVar('baseUrl')
  const answer = await bru.sendRequest({ url: `${base}/token`, method: 'POST', data: {} })
  bru.setVar('token', answer.data.access_token)
  bru.setVar('tokenEnd', now + answer.data.expires_in * 1000)
}

req.setHeader('Authorization', `Bearer ${bru.getVar('token')}`)
