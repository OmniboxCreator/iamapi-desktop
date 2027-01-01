curl 'https://api.shop.example/customers?notify=yes' \
  -H 'X-Client: docs' \
  --json '{"name": "Ada Martin"}' \
  --max-time 10
