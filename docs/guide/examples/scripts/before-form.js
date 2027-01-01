const base = bru.getEnvVar('baseUrl')

const answer = await bru.sendRequest({
  url: `${base}/echo`,
  method: 'POST',
  headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
  data: { grant_type: 'client_credentials', scope: 'read write' },
})

console.log(answer.data.body)
