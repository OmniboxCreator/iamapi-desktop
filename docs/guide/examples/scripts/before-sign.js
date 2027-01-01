const CryptoJS = require('crypto-js')

const date = new Date().toISOString()
const text = [req.getMethod(), req.getPath(), date].join('\n')
const signature = CryptoJS.HmacSHA256(text, bru.getSecretVar('apiKey')).toString()

req.setHeader('X-Date', date)
req.setHeader('X-Signature', signature)
