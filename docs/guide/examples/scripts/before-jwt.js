const jwt = require('jsonwebtoken')

const token = jwt.sign({ sub: 'shop', aud: 'api' }, bru.getSecretVar('apiKey'), { expiresIn: '5m' })
req.setHeader('Authorization', `Bearer ${token}`)
