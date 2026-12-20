# `repvape-server` (Rust / Axum + Tokio + SQLite)

Single static binary Luau VM build-and-serve service.

## Build & Run

```bash
cargo build --release -p repvape-server
OBF_MASTER_SECRET="$(openssl rand -hex 32)" \
OBF_ADMIN_KEY="your-admin-key" \
./target/release/repvape-server
```

Listens on `127.0.0.1:8787` by default (can sit behind Cloudflare or nginx on a custom domain).

## Environment Variables

- `OBF_MASTER_SECRET`: Server master secret for HKDF-SHA256 & HMAC-SHA256 (never commit to git).
- `OBF_ADMIN_KEY`: Initial admin key (stored hashed with Argon2id in SQLite).
- `OBF_BIND`: Bind address (default `127.0.0.1:8787`).
- `OBF_DB_PATH`: SQLite path (default `server/obf_server.db`).
- `OBF_TOKEN_TTL`: Chunk token TTL in seconds (default `60`).
- `OBF_RATE_LIMIT`: Token-bucket burst/rate per key & per IP (default `20`).
- `OBF_RATE_WINDOW`: Rate-limit window in seconds (default `60`).
- `OBF_CHUNK_SIZE`: Encrypted chunk size in bytes (default `16384`).
- `OBF_PUBLIC_BASE_URL`: Public origin override when behind a reverse proxy.
