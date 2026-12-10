---
contents:
- id: 1
  label: Client
  language: rust
createdAt: 1796940308244
description: null
folderId: 1
id: 1
isDeleted: 0
isFavorites: 0
name: HTTP client
tags:
- 1
updatedAt: 1796940308244
---

## Fragment: Client
```rust
use reqwest::Client;

pub fn client() -> Client {
    Client::builder()
        .user_agent("masscode-rune")
        .build()
        .expect("client")
}
```
