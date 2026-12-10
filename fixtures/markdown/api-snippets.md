---
contents:
  - id: 1
    label: Fetch user
    language: typescript
  - id: 2
    label: SQL
    language: sql
createdAt: 1700000000000
description: Examples
folderId: null
id: 7
isDeleted: 0
isFavorites: 1
name: API snippets
tags:
  - 2
updatedAt: 1700000001000
---

## Fragment: Fetch user
```typescript
export async function fetchUser(id: string) {
  return api(`/users/${id}`)
}
```

## Fragment: SQL
````sql
select '```' as fence_example;
````
