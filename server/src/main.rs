//! `repvape-server`: Axum + Tokio + SQLite build-and-serve Luau VM obfuscation service.
//!
//! Security properties:
//! - Master secret comes from `OBF_MASTER_SECRET` env var (never hardcoded in code or git).
//! - All secret key buffers are wrapped in `Zeroizing` so they are wiped on drop.
//! - User/admin API keys are stored ONLY as Argon2id PHC hashes (never plaintext).
//! - HWIDs are stored ONLY as HMAC-SHA256(master_secret, hwid) (never raw HWIDs).
//! - Master scripts and compiled VM builds are encrypted at rest with ChaCha20-Poly1305 AEAD.
//! - Per-request `/pack` derives fresh pack keys via HKDF-SHA256(master_secret, random_salt),
//!   derives per-chunk keys via HKDF-SHA256(pack_key, token, chunk_idx), and encrypts every
//!   chunk with ChaCha20-Poly1305 AEAD (96-bit random nonce, 128-bit tag, AAD = pack_id:idx).
//! - Tokens are 32 random bytes (base64url), 60 s TTL (configurable), bound to key_id + HWID hash,
//!   checked with constant-time comparison (`subtle::ConstantTimeEq`).
//! - Per-key and per-IP in-memory token-bucket rate limiter (default 20 req/min).

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::rngs::OsRng;
use rand::RngCore;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use vm_core::compile_to_vm_stage1;
use vm_core::crypto::{
    aead_decrypt, aead_encrypt, ct_eq, derive_pack_key, generate_token, hmac_hwid,
};
use vm_core::wrapper::build_aead_staged_pack;
use zeroize::Zeroizing;

struct Config {
    bind_addr: String,
    master_secret: Zeroizing<Vec<u8>>,
    token_ttl_secs: u64,
    chunk_size: usize,
    public_base_url: Option<String>,
}

struct TokenBucket {
    tokens: f64,
    last_refill: Instant,
}

struct RateLimiter {
    capacity: f64,
    refill_per_sec: f64,
    buckets: Mutex<HashMap<String, TokenBucket>>,
}

impl RateLimiter {
    fn new(capacity: f64, window_secs: f64) -> Self {
        Self {
            capacity,
            refill_per_sec: capacity / window_secs.max(1.0),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    fn allow(&self, key: &str) -> bool {
        let mut map = self.buckets.lock().unwrap();
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_insert(TokenBucket {
            tokens: self.capacity,
            last_refill: now,
        });
        let elapsed = now.duration_since(entry.last_refill).as_secs_f64();
        entry.tokens = (entry.tokens + elapsed * self.refill_per_sec).min(self.capacity);
        entry.last_refill = now;
        if entry.tokens >= 1.0 {
            entry.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

struct AppState {
    cfg: Config,
    db: Mutex<Connection>,
    limiter: RateLimiter,
}

#[derive(Debug)]
struct ApiErr(StatusCode, String);

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "detail": self.1 });
        (self.0, Json(body)).into_response()
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn hash_api_key(plain_key: &str) -> Result<String, ApiErr> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(plain_key.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "key hash failed".into()))
}

fn verify_api_key_hash(plain_key: &str, phc: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    Argon2::default()
        .verify_password(plain_key.as_bytes(), &parsed)
        .is_ok()
}

fn init_db(db_path: &str, admin_key: Option<&str>) -> Result<Connection, rusqlite::Error> {
    if let Some(parent) = std::path::Path::new(db_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS api_keys (
            key_id TEXT PRIMARY KEY,
            key_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'user',
            hwid_hash BLOB,
            build_limit INTEGER NOT NULL DEFAULT 50,
            builds_used INTEGER NOT NULL DEFAULT 0,
            active INTEGER NOT NULL DEFAULT 1,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS scripts (
            script_id TEXT PRIMARY KEY,
            salt BLOB NOT NULL,
            source_aead BLOB NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS builds (
            build_id TEXT PRIMARY KEY,
            script_id TEXT NOT NULL,
            salt BLOB NOT NULL,
            vm_stage1_aead BLOB NOT NULL,
            vm_len INTEGER NOT NULL,
            vm_hash INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS packs (
            pack_id TEXT PRIMARY KEY,
            token TEXT UNIQUE NOT NULL,
            key_id TEXT NOT NULL,
            hwid_hash BLOB NOT NULL,
            chunks_json TEXT NOT NULL,
            expires_at INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        );
        ",
    )?;

    if let Some(adm) = admin_key {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM api_keys WHERE key_id = 'admin_default'",
            [],
            |r| r.get(0),
        )?;
        if count == 0 {
            let kh = hash_api_key(adm).expect("argon2 hash admin key");
            conn.execute(
                "INSERT INTO api_keys (key_id, key_hash, role, hwid_hash, build_limit, builds_used, active, created_at)
                 VALUES ('admin_default', ?1, 'admin', NULL, 100000, 0, 1, ?2)",
                params![kh, now_unix()],
            )?;
        }
    }
    Ok(conn)
}

#[derive(Clone)]
struct KeyRecord {
    key_id: String,
    role: String,
    hwid_hash: Option<Vec<u8>>,
    build_limit: i64,
    builds_used: i64,
}

fn authenticate_key(
    conn: &Connection,
    plain_key: &str,
    require_admin: bool,
) -> Result<KeyRecord, ApiErr> {
    if plain_key.is_empty() {
        return Err(ApiErr(StatusCode::FORBIDDEN, "missing api key".into()));
    }
    let mut stmt = conn
        .prepare(
            "SELECT key_id, key_hash, role, hwid_hash, build_limit, builds_used
             FROM api_keys WHERE active = 1",
        )
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<Vec<u8>>>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    let mut matched: Option<KeyRecord> = None;
    for row in rows.flatten() {
        if verify_api_key_hash(plain_key, &row.1) {
            matched = Some(KeyRecord {
                key_id: row.0,
                role: row.2,
                hwid_hash: row.3,
                build_limit: row.4,
                builds_used: row.5,
            });
            break;
        }
    }

    let rec = matched.ok_or_else(|| ApiErr(StatusCode::FORBIDDEN, "invalid api key".into()))?;
    if require_admin && rec.role != "admin" {
        return Err(ApiErr(StatusCode::FORBIDDEN, "admin key required".into()));
    }
    Ok(rec)
}

fn encrypt_at_rest(master: &[u8], aad: &[u8], data: &[u8]) -> Result<([u8; 32], Vec<u8>), ApiErr> {
    let mut salt = [0u8; 32];
    OsRng.fill_bytes(&mut salt);
    let key = derive_pack_key(master, &salt);
    let blob = aead_encrypt(&key, aad, data, &mut OsRng)
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "aead encrypt failed".into()))?;
    Ok((salt, blob))
}

fn decrypt_at_rest(
    master: &[u8],
    salt_slice: &[u8],
    aad: &[u8],
    blob: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ApiErr> {
    let salt: [u8; 32] = salt_slice
        .try_into()
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "corrupt salt".into()))?;
    let key = derive_pack_key(master, &salt);
    aead_decrypt(&key, aad, blob)
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "aead decrypt failed".into()))
}

fn infer_base_url(cfg: &Config, headers: &HeaderMap) -> String {
    if let Some(ref pub_url) = cfg.public_base_url {
        return pub_url.clone();
    }
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&cfg.bind_addr);
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    format!("{proto}://{host}")
}

fn random_hex(nbytes: usize) -> String {
    let mut b = vec![0u8; nbytes];
    OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

// ---- Request / Response DTOs ----

#[derive(Deserialize)]
struct CreateKeyReq {
    api_key: Option<String>,
    hwid: Option<String>,
    role: Option<String>,
    build_limit: Option<i64>,
}

#[derive(Deserialize)]
struct BuildReq {
    source: Option<String>,
    script_id: Option<String>,
    seed: Option<u64>,
}

#[derive(Deserialize)]
struct PackReq {
    key: String,
    hwid: String,
    script_id: Option<String>,
    build_id: Option<String>,
    rebuild: Option<bool>,
}

#[derive(Deserialize)]
struct PackQuery {
    key: String,
    hwid: String,
    script_id: Option<String>,
    build_id: Option<String>,
    raw: Option<u8>,
}

#[derive(Deserialize)]
struct ChunkQuery {
    hwid: Option<String>,
}

#[derive(Serialize)]
struct PackResp {
    pack_id: String,
    token: String,
    expires_in: u64,
    chunks: usize,
    stage0: String,
}

// ---- Handlers ----

async fn health(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "engine": "repvape-server-rust",
        "token_ttl": st.cfg.token_ttl_secs,
    }))
}

async fn create_key(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateKeyReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let admin_key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let conn = st.db.lock().unwrap();
    let _ = authenticate_key(&conn, admin_key, true)?;

    let plain_new_key = Zeroizing::new(
        req.api_key
            .unwrap_or_else(|| format!("key_{}", random_hex(16))),
    );
    let key_id = format!("kid_{}", random_hex(8));
    let key_hash = hash_api_key(&plain_new_key)?;
    let role = req.role.unwrap_or_else(|| "user".to_string());
    let build_limit = req.build_limit.unwrap_or(50);
    let hwid_hash: Option<Vec<u8>> = req
        .hwid
        .as_deref()
        .map(|h| hmac_hwid(&st.cfg.master_secret, h).to_vec());

    conn.execute(
        "INSERT INTO api_keys (key_id, key_hash, role, hwid_hash, build_limit, builds_used, active, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, ?6)",
        params![key_id, key_hash, role, hwid_hash, build_limit, now_unix()],
    )
    .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db insert failed".into()))?;

    Ok(Json(serde_json::json!({
        "key_id": key_id,
        "api_key": *plain_new_key,
        "role": role,
        "build_limit": build_limit,
    })))
}

async fn build_script(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<BuildReq>,
) -> Result<impl IntoResponse, ApiErr> {
    if !st.limiter.allow(&format!("ip:{}", addr.ip())) {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded".into(),
        ));
    }

    let api_key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let conn = st.db.lock().unwrap();
    let key_rec = authenticate_key(&conn, api_key, false)?;

    if !st.limiter.allow(&format!("key:{}", key_rec.key_id)) {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded".into(),
        ));
    }
    if key_rec.builds_used >= key_rec.build_limit {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "per-key build limit reached".into(),
        ));
    }

    let script_id = req
        .script_id
        .unwrap_or_else(|| format!("scr_{}", random_hex(8)));

    let source_text: Zeroizing<String> = if let Some(src) = req.source {
        let aad = format!("script:{script_id}");
        let (salt, blob) = encrypt_at_rest(&st.cfg.master_secret, aad.as_bytes(), src.as_bytes())?;
        conn.execute(
            "INSERT OR REPLACE INTO scripts (script_id, salt, source_aead, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![script_id, &salt[..], blob, now_unix()],
        )
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;
        Zeroizing::new(src)
    } else {
        let row: (Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT salt, source_aead FROM scripts WHERE script_id = ?1",
                params![script_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| ApiErr(StatusCode::NOT_FOUND, "script_id not found".into()))?;
        let aad = format!("script:{script_id}");
        let pt = decrypt_at_rest(&st.cfg.master_secret, &row.0, aad.as_bytes(), &row.1)?;
        let s = String::from_utf8(pt.to_vec())
            .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "utf8 error".into()))?;
        Zeroizing::new(s)
    };

    let seed = req.seed.unwrap_or_else(|| OsRng.next_u64());
    let (vm_code, stats) = compile_to_vm_stage1(&source_text, seed)
        .map_err(|e| ApiErr(StatusCode::BAD_REQUEST, e.to_string()))?;

    let build_id = format!("bld_{}", random_hex(10));
    let aad = format!("build:{build_id}");
    let (salt, blob) = encrypt_at_rest(&st.cfg.master_secret, aad.as_bytes(), vm_code.as_bytes())?;

    conn.execute(
        "INSERT INTO builds (build_id, script_id, salt, vm_stage1_aead, vm_len, vm_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            build_id,
            script_id,
            &salt[..],
            blob,
            stats.program_len as i64,
            stats.program_hash as i64,
            now_unix()
        ],
    )
    .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    conn.execute(
        "UPDATE api_keys SET builds_used = builds_used + 1 WHERE key_id = ?1",
        params![key_rec.key_id],
    )
    .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    Ok(Json(serde_json::json!({
        "build_id": build_id,
        "script_id": script_id,
        "vm_len": stats.program_len,
        "vm_hash": stats.program_hash,
    })))
}

fn issue_pack_inner(
    st: &AppState,
    client_ip: &str,
    headers: &HeaderMap,
    key: &str,
    hwid: &str,
    script_id: Option<&str>,
    build_id: Option<&str>,
    rebuild: bool,
) -> Result<PackResp, ApiErr> {
    if !st.limiter.allow(&format!("ip:{client_ip}")) {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded".into(),
        ));
    }
    if key.is_empty() || hwid.trim().len() < 3 {
        return Err(ApiErr(
            StatusCode::FORBIDDEN,
            "valid key and hwid required".into(),
        ));
    }

    let conn = st.db.lock().unwrap();
    let key_rec = authenticate_key(&conn, key, false)?;
    if !st.limiter.allow(&format!("key:{}", key_rec.key_id)) {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded".into(),
        ));
    }

    let hwid_mac = hmac_hwid(&st.cfg.master_secret, hwid);
    match &key_rec.hwid_hash {
        Some(stored) => {
            if !ct_eq(stored, &hwid_mac) {
                return Err(ApiErr(StatusCode::FORBIDDEN, "hwid mismatch".into()));
            }
        }
        None => {
            conn.execute(
                "UPDATE api_keys SET hwid_hash = ?1 WHERE key_id = ?2",
                params![&hwid_mac[..], key_rec.key_id],
            )
            .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;
        }
    }

    let vm_stage1: Zeroizing<Vec<u8>> = if rebuild {
        let sid = script_id
            .ok_or_else(|| ApiErr(StatusCode::BAD_REQUEST, "script_id required for rebuild".into()))?;
        let row: (Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT salt, source_aead FROM scripts WHERE script_id = ?1",
                params![sid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| ApiErr(StatusCode::NOT_FOUND, "script_id not found".into()))?;
        let aad = format!("script:{sid}");
        let pt = decrypt_at_rest(&st.cfg.master_secret, &row.0, aad.as_bytes(), &row.1)?;
        let src = std::str::from_utf8(&pt)
            .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "utf8 error".into()))?;
        let (code, _) = compile_to_vm_stage1(src, OsRng.next_u64())
            .map_err(|e| ApiErr(StatusCode::BAD_REQUEST, e.to_string()))?;
        Zeroizing::new(code.into_bytes())
    } else if let Some(bid) = build_id {
        let row: (Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT salt, vm_stage1_aead FROM builds WHERE build_id = ?1",
                params![bid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| ApiErr(StatusCode::NOT_FOUND, "build_id not found".into()))?;
        let aad = format!("build:{bid}");
        decrypt_at_rest(&st.cfg.master_secret, &row.0, aad.as_bytes(), &row.1)?
    } else if let Some(sid) = script_id {
        let row: (String, Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT build_id, salt, vm_stage1_aead FROM builds WHERE script_id = ?1 ORDER BY created_at DESC LIMIT 1",
                params![sid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| ApiErr(StatusCode::NOT_FOUND, "no build for script_id".into()))?;
        let aad = format!("build:{}", row.0);
        decrypt_at_rest(&st.cfg.master_secret, &row.1, aad.as_bytes(), &row.2)?
    } else {
        let row: (String, Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT build_id, salt, vm_stage1_aead FROM builds ORDER BY created_at DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| ApiErr(StatusCode::NOT_FOUND, "no builds available".into()))?;
        let aad = format!("build:{}", row.0);
        decrypt_at_rest(&st.cfg.master_secret, &row.1, aad.as_bytes(), &row.2)?
    };

    let now = now_unix();
    let _ = conn.execute("DELETE FROM packs WHERE expires_at < ?1", params![now]);

    let pack_id = format!("pk_{}", random_hex(10));
    let token = generate_token(&mut OsRng);
    let mut pack_salt = [0u8; 32];
    OsRng.fill_bytes(&mut pack_salt);
    let pack_key = derive_pack_key(&st.cfg.master_secret, &pack_salt);
    let base_url = infer_base_url(&st.cfg, headers);

    let (stage0, enc_chunks) = build_aead_staged_pack(
        &vm_stage1,
        &pack_id,
        &token,
        &pack_key,
        &base_url,
        st.cfg.chunk_size,
        &mut OsRng,
    )
    .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "pack build failed".into()))?;

    let chunks_json = serde_json::to_string(&enc_chunks)
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "serialize failed".into()))?;
    let expires_at = now + st.cfg.token_ttl_secs as i64;

    conn.execute(
        "INSERT INTO packs (pack_id, token, key_id, hwid_hash, chunks_json, expires_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            pack_id,
            token,
            key_rec.key_id,
            &hwid_mac[..],
            chunks_json,
            expires_at,
            now
        ],
    )
    .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    Ok(PackResp {
        pack_id,
        token,
        expires_in: st.cfg.token_ttl_secs,
        chunks: enc_chunks.len(),
        stage0,
    })
}

async fn post_pack(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<PackReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let resp = issue_pack_inner(
        &st,
        &addr.ip().to_string(),
        &headers,
        &req.key,
        &req.hwid,
        req.script_id.as_deref(),
        req.build_id.as_deref(),
        req.rebuild.unwrap_or(false),
    )?;
    Ok(Json(resp))
}

async fn get_pack(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<PackQuery>,
) -> Result<Response, ApiErr> {
    let resp = issue_pack_inner(
        &st,
        &addr.ip().to_string(),
        &headers,
        &q.key,
        &q.hwid,
        q.script_id.as_deref(),
        q.build_id.as_deref(),
        false,
    )?;
    if q.raw.unwrap_or(1) != 0 {
        Ok((StatusCode::OK, resp.stage0).into_response())
    } else {
        Ok(Json(resp).into_response())
    }
}

async fn get_chunk(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path((token, n)): Path<(String, usize)>,
    Query(q): Query<ChunkQuery>,
) -> Result<impl IntoResponse, ApiErr> {
    if !st.limiter.allow(&format!("ip:{}", addr.ip())) {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded".into(),
        ));
    }

    let conn = st.db.lock().unwrap();
    let now = now_unix();

    // Fetch active (unexpired) packs and match token using constant-time comparison
    let mut stmt = conn
        .prepare("SELECT token, key_id, hwid_hash, chunks_json, expires_at FROM packs")
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    let mut found: Option<(String, String, Vec<u8>, String, i64)> = None;
    for row in rows.flatten() {
        if ct_eq(row.0.as_bytes(), token.as_bytes()) {
            found = Some(row);
            break;
        }
    }

    let (stored_tok, key_id, hwid_hash, chunks_json, expires_at) =
        found.ok_or_else(|| ApiErr(StatusCode::FORBIDDEN, "invalid or expired token".into()))?;

    if now > expires_at {
        let _ = conn.execute("DELETE FROM packs WHERE token = ?1", params![stored_tok]);
        return Err(ApiErr(StatusCode::FORBIDDEN, "token expired".into()));
    }

    if !st.limiter.allow(&format!("key:{key_id}")) {
        return Err(ApiErr(
            StatusCode::TOO_MANY_REQUESTS,
            "rate limit exceeded".into(),
        ));
    }

    let req_hwid = headers
        .get("x-hwid")
        .and_then(|v| v.to_str().ok())
        .or(q.hwid.as_deref());
    if let Some(h) = req_hwid {
        let mac = hmac_hwid(&st.cfg.master_secret, h);
        if !ct_eq(&hwid_hash, &mac) {
            return Err(ApiErr(StatusCode::FORBIDDEN, "hwid mismatch".into()));
        }
    }

    let chunks: Vec<String> = serde_json::from_str(&chunks_json)
        .map_err(|_| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "corrupt chunks".into()))?;
    if n == 0 || n > chunks.len() {
        return Err(ApiErr(
            StatusCode::NOT_FOUND,
            "chunk index out of range".into(),
        ));
    }

    Ok((StatusCode::OK, chunks[n - 1].clone()))
}

#[tokio::main]
async fn main() {
    let bind_addr = std::env::var("OBF_BIND").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let db_path = std::env::var("OBF_DB_PATH").unwrap_or_else(|_| "server/obf_server.db".to_string());
    let master_secret = match std::env::var("OBF_MASTER_SECRET") {
        Ok(s) if !s.is_empty() => Zeroizing::new(s.into_bytes()),
        _ => {
            eprintln!("WARNING: OBF_MASTER_SECRET not set; generating ephemeral secret for this session");
            let mut buf = vec![0u8; 32];
            OsRng.fill_bytes(&mut buf);
            Zeroizing::new(buf)
        }
    };
    let admin_key = std::env::var("OBF_ADMIN_KEY").ok().filter(|s| !s.is_empty());
    let token_ttl_secs: u64 = std::env::var("OBF_TOKEN_TTL")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let rate_limit: f64 = std::env::var("OBF_RATE_LIMIT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20.0);
    let rate_window_secs: f64 = std::env::var("OBF_RATE_WINDOW")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60.0);
    let chunk_size: usize = std::env::var("OBF_CHUNK_SIZE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(16384);
    let public_base_url = std::env::var("OBF_PUBLIC_BASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_string());

    let conn = init_db(&db_path, admin_key.as_deref()).expect("failed to initialize sqlite db");
    let state = Arc::new(AppState {
        cfg: Config {
            bind_addr: bind_addr.clone(),
            master_secret,
            token_ttl_secs,
            chunk_size,
            public_base_url,
        },
        db: Mutex::new(conn),
        limiter: RateLimiter::new(rate_limit, rate_window_secs),
    });

    let app = Router::new()
        .route("/health", get(health))
        .route("/keys", post(create_key))
        .route("/build", post(build_script))
        .route("/pack", post(post_pack).get(get_pack))
        .route("/chunk/{token}/{n}", get(get_chunk))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .expect("failed to bind listener");
    eprintln!("repvape-server listening on http://{bind_addr}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .expect("server error");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_argon2_key_hashing_and_rate_limiter() {
        let h = hash_api_key("my-secret-key").unwrap();
        assert!(!h.contains("my-secret-key"));
        assert!(verify_api_key_hash("my-secret-key", &h));
        assert!(!verify_api_key_hash("wrong-key", &h));

        let lim = RateLimiter::new(3.0, 60.0);
        assert!(lim.allow("k1"));
        assert!(lim.allow("k1"));
        assert!(lim.allow("k1"));
        assert!(!lim.allow("k1"));
        assert!(lim.allow("k2"));
    }
}
