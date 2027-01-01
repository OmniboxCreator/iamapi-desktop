if (!bru.hasVar('customerId')) {
  console.log('no customer yet, nothing is sent')
  bru.runner.skipRequest()
}
