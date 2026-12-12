---
id: 2
name: Create product
folderId: 1
protocol: null
method: POST
url: '{{baseUrl}}/products'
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
bodyType: json
body: |-
  {
    "name": "Snippet expansion pack",
    "price": 19
  }
formData: []
auth:
  type: none
isDeleted: 0
isFavorites: 0
createdAt: 1797058300381
updatedAt: 1797058300382
---
Create a product in the demo store.