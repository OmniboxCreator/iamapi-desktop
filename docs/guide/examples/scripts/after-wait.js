const base = bru.getEnvVar('baseUrl')
let state = res.body.state

for (let turn = 0; state === 'running' && turn < 10; turn++) {
  await bru.sleep(200)
  const answer = await bru.sendRequest(`${base}/jobs/7`)
  state = answer.data.state
}

test('the job ends', () => expect(state).to.equal('done'))
