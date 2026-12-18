---
id: 2
name: Create product
folderId: 1
protocol: null
method: POST
url: http://127.0.0.1:8931/graphql
headers:
- key: accept
  value: application/json
  enabled: true
- key: x-demo-space
  value: masscode
  enabled: true
query:
- key: limit
  value: '25'
  enabled: true
bodyType: graphql
body: '{"query": "", "variables": "{}", "operationName": ""}'
formData: []
auth:
  type: none
isDeleted: 0
isFavorites: 0
createdAt: 1797274869920
updatedAt: 1797274869920
---
Create a product in the demo store.