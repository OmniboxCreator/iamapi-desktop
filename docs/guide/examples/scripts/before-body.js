const body = req.getBody()

body.total = body.items.reduce((sum, item) => sum + item.price, 0)
req.setBody(body)
