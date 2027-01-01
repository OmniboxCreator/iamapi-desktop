const answer = await bru.runRequest('Customers/Read a customer')

req.setHeader('X-Customer', answer.data.name)
