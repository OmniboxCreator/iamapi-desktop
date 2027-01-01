const { format } = require('./lib/money.js')

req.setHeader('X-Price', format(1250, bru.getEnvVar('currency')))
