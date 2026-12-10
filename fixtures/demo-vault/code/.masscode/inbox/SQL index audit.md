---
contents:
- id: 2
  label: Missing indexes
  language: sql
createdAt: 1796940308244
description: null
folderId: null
id: 2
isDeleted: 0
isFavorites: 0
name: SQL index audit
tags:
- 1
updatedAt: 1796940308245
---

## Fragment: Missing indexes
```sql
select schemaname, relname, seq_scan, idx_scan
from pg_stat_user_tables
where seq_scan > idx_scan
order by seq_scan desc;
```
