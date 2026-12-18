---
id: 1
name: Products list
folderId: 1
protocol: null
method: GET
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
bodyType: none
body: null
formData: []
auth:
  type: none
runtime:
  assertions:
  - name: status ok
    source: status
    operator: eq
    expected: 200
isDeleted: 0
isFavorites: 0
createdAt: 1797274869917
updatedAt: 1797274869918
---
List storefront products with pagination and category filters.