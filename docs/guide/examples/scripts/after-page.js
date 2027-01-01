const template = `
  <h1>{{total}} customers</h1>
  <ul>{{#each items}}<li>{{name}}</li>{{/each}}</ul>
`

bru.visualize('html', { template, data: res.body })
