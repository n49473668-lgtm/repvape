//! Client-side multi-stage wrapper (LZ77 + RC4 + post-cipher + shuffled B64 + chunks)
//! and server-staged ChaCha20-Poly1305 AEAD + HKDF-SHA256 pack builder.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use rand::seq::SliceRandom;
use rand::{Rng, RngCore};
use zeroize::Zeroizing;

use crate::crypto::{
    aead_encrypt, b64url_encode, chunk_aad, derive_chunk_key, CryptoError,
};

const ALPHABET_POOL: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+-_.~!@#$%^&*()[]{}<>:;,?/|";

const RESERVED: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "goto", "continue",
    "string", "table", "math", "bit32", "loadstring", "load", "error", "print", "pcall", "select",
    "type", "tostring", "tonumber", "pairs", "ipairs", "next", "setmetatable", "getmetatable",
    "rawget", "game", "workspace", "task",
];

const NAME_KEYS: &[&str] = &[
    "sb", "cb", "tc", "unp", "cr", "fl", "bx", "al", "ka", "kb", "kc", "raw", "ord", "dc", "lut",
    "key", "klen", "nchunk", "parts", "s", "n", "enc", "en", "p", "c1", "c2", "c3", "c4", "rem",
    "S", "j", "i", "k", "t", "m", "mask", "win", "wp", "buf", "bn", "pn", "emit", "byte", "q",
    "ctrl", "bit", "lo", "hi", "v", "dist", "ln", "x", "idx", "src", "ld", "fn", "err", "h", "za",
    "zb", "zc", "zd", "parts2",
];

/// Rolling hash: `h = (h * 131 + byte) % 2147483647`.
pub fn rolling_hash(data: &[u8]) -> u64 {
    let mut h: u64 = 0;
    for &b in data {
        h = (h * 131 + b as u64) % 2_147_483_647;
    }
    h
}

/// LZ77 compression: window 4096, match length 3..18.
pub fn lz_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    let n = data.len();
    const WINDOW: usize = 4096;
    const MAX_LEN: usize = 18;
    let mut table: HashMap<[u8; 3], usize> = HashMap::with_capacity(n.min(65536));
    let mut tokens: Vec<(bool, u16, u16)> = Vec::with_capacity(8);

    let flush = |toks: &mut Vec<(bool, u16, u16)>, out: &mut Vec<u8>| {
        if toks.is_empty() {
            return;
        }
        let mut ctrl = 0u8;
        let mut body = Vec::with_capacity(16);
        for (idx, &(is_lit, a, b)) in toks.iter().enumerate() {
            if is_lit {
                ctrl |= 1 << idx;
                body.push(a as u8);
            } else {
                let v = ((a - 1) << 4) | (b - 3);
                body.push((v & 0xFF) as u8);
                body.push((v >> 8) as u8);
            }
        }
        out.push(ctrl);
        out.extend_from_slice(&body);
        toks.clear();
    };

    let mut i = 0usize;
    while i < n {
        let mut best_len = 0usize;
        let mut best_pos = 0usize;
        if i + 3 <= n {
            let key = [data[i], data[i + 1], data[i + 2]];
            if let Some(&pos) = table.get(&key) {
                if i > pos && i - pos <= WINDOW {
                    let limit = MAX_LEN.min(n - i);
                    let mut len = 3;
                    while len < limit && data[pos + len] == data[i + len] {
                        len += 1;
                    }
                    best_len = len;
                    best_pos = pos;
                }
            }
        }
        if best_len >= 3 {
            tokens.push((false, (i - best_pos) as u16, best_len as u16));
            for k in 0..best_len {
                if i + k + 3 <= n {
                    table.insert([data[i + k], data[i + k + 1], data[i + k + 2]], i + k);
                }
            }
            i += best_len;
        } else {
            tokens.push((true, data[i] as u16, 0));
            if i + 3 <= n {
                table.insert([data[i], data[i + 1], data[i + 2]], i);
            }
            i += 1;
        }
        if tokens.len() == 8 {
            flush(&mut tokens, &mut out);
        }
    }
    flush(&mut tokens, &mut out);
    out
}

/// Client-side obfuscation wrapper stream cipher (RC4, per spec for Luau client wrapper stages).
fn rc4_transform(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s = [0u8; 256];
    for (i, v) in s.iter_mut().enumerate() {
        *v = i as u8;
    }
    let mut j: u8 = 0;
    let klen = key.len();
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % klen]);
        s.swap(i, j as usize);
    }
    let mut i: u8 = 0;
    let mut j: u8 = 0;
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        let k = s[s[i as usize].wrapping_add(s[j as usize]) as usize];
        out.push(b ^ k);
    }
    out
}

fn post_forward(data: &[u8], ma: u64, mb: u64, mc: u64, mm: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (idx, &b) in data.iter().enumerate() {
        let i = (idx + 1) as u64;
        let mask = ((i * ma + ((i * i) % mm) * mb + mc) % 256) as u8;
        out.push((b ^ mask).wrapping_add((i % 256) as u8));
    }
    out
}

fn b64_custom_encode(data: &[u8], alphabet: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() * 4) / 3 + 4);
    let n = data.len();
    let mut i = 0;
    while i < n {
        let b0 = data[i] as usize;
        let b1 = if i + 1 < n { data[i + 1] as usize } else { 0 };
        let b2 = if i + 2 < n { data[i + 2] as usize } else { 0 };
        out.push(alphabet[b0 >> 2] as char);
        out.push(alphabet[((b0 & 3) << 4) | (b1 >> 4)] as char);
        if i + 1 < n {
            out.push(alphabet[((b1 & 15) << 2) | (b2 >> 6)] as char);
        }
        if i + 2 < n {
            out.push(alphabet[b2 & 63] as char);
        }
        i += 3;
    }
    out
}

fn gen_layer_names(rng: &mut impl Rng) -> HashMap<&'static str, String> {
    let reserved: HashSet<&str> = RESERVED.iter().copied().collect();
    let mut pool = Vec::new();
    for ch in b'a'..=b'z' {
        let s = (ch as char).to_string();
        if !reserved.contains(s.as_str()) {
            pool.push(s);
        }
    }
    for a in b'a'..=b'z' {
        for b in b"xyzqk" {
            let s = format!("{}{}", a as char, *b as char);
            if !reserved.contains(s.as_str()) {
                pool.push(s);
            }
        }
    }
    pool.shuffle(rng);
    let mut map = HashMap::new();
    for (i, &k) in NAME_KEYS.iter().enumerate() {
        map.insert(k, pool[i].clone());
    }
    map
}

fn make_junk(rng: &mut impl Rng, nm: &HashMap<&'static str, String>, count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        if i > 0 {
            out.push(' ');
        }
        let r1: u32 = rng.gen_range(2..50);
        let r2: u32 = rng.gen_range(2..50);
        let r3: u32 = rng.gen_range(2..200);
        let r4: u32 = rng.gen_range(0..97);
        let _ = write!(
            out,
            "local {},{}={},{} if(({}*{}+{})%97)=={} then local {}=0 for {}=1,0 do {}+={} end end",
            nm["za"], nm["zd"], r1, r2, nm["za"], nm["zd"], r3, r4, nm["zb"], nm["zc"], nm["zb"], nm["zc"]
        );
    }
    out
}

pub fn wrap_single_stage(payload: &[u8], rng: &mut impl Rng, selftest: bool) -> String {
    let nm = gen_layer_names(rng);
    let mut key = Zeroizing::new([0u8; 32]);
    rng.fill_bytes(&mut *key);

    let mut pool = ALPHABET_POOL.to_vec();
    pool.shuffle(rng);
    let alphabet = &pool[..64];
    let alphabet_str = std::str::from_utf8(alphabet).unwrap();

    let ma: u64 = rng.gen_range(7..251);
    let mb: u64 = rng.gen_range(7..251);
    let mc: u64 = rng.gen_range(0..256);
    let primes = [199u64, 211, 223, 227, 229, 233, 239, 241, 251];
    let mm = *primes.choose(rng).unwrap();

    let packed = lz_compress(payload);
    let cipher = post_forward(&rc4_transform(&*key, &packed), ma, mb, mc, mm);
    let encoded = b64_custom_encode(&cipher, alphabet);

    let chunk_size: usize = rng.gen_range(2400..=3600);
    let real: Vec<&str> = encoded
        .as_bytes()
        .chunks(chunk_size)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    let nchunks = real.len();
    let ndummy = if nchunks > 1 {
        (nchunks / 25).max(2).min(10)
    } else {
        0
    };

    let mut entries: Vec<(usize, String)> = real
        .iter()
        .enumerate()
        .map(|(i, s)| (i + 1, (*s).to_string()))
        .collect();
    for _ in 0..ndummy {
        let dlen = rng.gen_range(800..=chunk_size);
        let mut dummy = String::with_capacity(dlen);
        for _ in 0..dlen {
            dummy.push(alphabet[rng.gen_range(0..64)] as char);
        }
        entries.push((0, dummy));
    }
    entries.shuffle(rng);

    let mut ka = [0u8; 32];
    rng.fill_bytes(&mut ka);
    let kc: u8 = rng.gen();
    let mut kb = [0u8; 32];
    for i in 0..32 {
        kb[i] = key[i].wrapping_sub(ka[i]).wrapping_sub(kc);
    }

    let join_u8 = |arr: &[u8]| -> String {
        arr.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    let chunks_s = entries
        .iter()
        .map(|(_, s)| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(",");
    let ord_s = entries
        .iter()
        .map(|(o, _)| o.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let junk_count = rng.gen_range(3..6);
    let junk = make_junk(rng, &nm, junk_count);

    let sb = &nm["sb"];
    let cb = &nm["cb"];
    let tc = &nm["tc"];
    let unp = &nm["unp"];
    let cr = &nm["cr"];
    let fl = &nm["fl"];
    let bx = &nm["bx"];
    let ld = &nm["ld"];
    let al = &nm["al"];
    let kan = &nm["ka"];
    let kbn = &nm["kb"];
    let kcn = &nm["kc"];
    let raw = &nm["raw"];
    let ord = &nm["ord"];
    let dc = &nm["dc"];
    let lut = &nm["lut"];
    let keyn = &nm["key"];
    let klen = &nm["klen"];
    let nchunk = &nm["nchunk"];
    let parts = &nm["parts"];
    let s = &nm["s"];
    let n = &nm["n"];
    let enc = &nm["enc"];
    let en = &nm["en"];
    let p = &nm["p"];
    let c1 = &nm["c1"];
    let c2 = &nm["c2"];
    let c3 = &nm["c3"];
    let c4 = &nm["c4"];
    let rem = &nm["rem"];
    let st = &nm["S"];
    let j = &nm["j"];
    let i = &nm["i"];
    let k = &nm["k"];
    let t = &nm["t"];
    let m = &nm["m"];
    let mask = &nm["mask"];
    let win = &nm["win"];
    let wp = &nm["wp"];
    let parts2 = &nm["parts2"];
    let pn = &nm["pn"];
    let buf = &nm["buf"];
    let bn = &nm["bn"];
    let emit = &nm["emit"];
    let byte = &nm["byte"];
    let q = &nm["q"];
    let ctrl = &nm["ctrl"];
    let bit = &nm["bit"];
    let lo = &nm["lo"];
    let hi = &nm["hi"];
    let v = &nm["v"];
    let dist = &nm["dist"];
    let ln = &nm["ln"];
    let x = &nm["x"];
    let idx = &nm["idx"];
    let src = &nm["src"];
    let fn_n = &nm["fn"];
    let err = &nm["err"];
    let h = &nm["h"];

    let mut out = format!(
        "local {sb},{cb},{tc},{unp},{cr},{fl},{bx},{ld}=string.byte,string.char,table.concat,table.unpack,table.create,math.floor,bit32.bxor,(loadstring or load) \
         local {al}=\"{alphabet_str}\" \
         local {kan}={{{kadata}}} \
         local {kbn}={{{kbdata}}} \
         local {kcn}={kc} \
         local {raw}={{{chunks_s}}} \
         local {ord}={{{ord_s}}} \
         {junk} \
         local function {dc}() \
         local {lut}={cr}(256,0) for {i}=1,64 do {lut}[{sb}({al},{i})]={i}-1 end \
         local {klen}=32 local {keyn}={cr}({klen},0) for {i}=1,{klen} do {keyn}[{i}]=({kan}[{i}]+{kbn}[{i}]+{kcn})%256 end \
         local {nchunk}=#{ord} local {parts}={{}} for {i}=1,{nchunk} do local {k}={ord}[{i}] if {k}>0 then {parts}[{k}]={raw}[{i}] end end \
         local {s}={tc}({parts}) local {n}=#{s} local {enc}={cr}({fl}({n}*3/4)+3,0) local {en}=0 local {p}=1 \
         while {p}<={n} do \
         local {c1}={lut}[{sb}({s},{p})] or 0 local {c2}={lut}[{sb}({s},{p}+1)] or 0 local {c3}={lut}[{sb}({s},{p}+2)] or 0 local {c4}={lut}[{sb}({s},{p}+3)] or 0 \
         local {rem}={n}-{p}+1 \
         {en}={en}+1 {enc}[{en}]=({c1}*4+{fl}({c2}/16))%256 \
         if {rem}>=3 then {en}={en}+1 {enc}[{en}]=(({c2}%16)*16+{fl}({c3}/4))%256 end \
         if {rem}>=4 then {en}={en}+1 {enc}[{en}]=(({c3}%4)*64+{c4})%256 end \
         {p}={p}+4 end \
         local {st}={cr}(256,0) for {i}=0,255 do {st}[{i}+1]={i} end \
         local {j}=0 for {i}=0,255 do {j}=({j}+{st}[{i}+1]+{keyn}[({i}%{klen})+1])%256 local {t}={st}[{i}+1] {st}[{i}+1]={st}[{j}+1] {st}[{j}+1]={t} end \
         local {i}=0 {j}=0 \
         for {m}=1,{en} do \
         {i}=({i}+1)%256 {j}=({j}+{st}[{i}+1])%256 local {t}={st}[{i}+1] {st}[{i}+1]={st}[{j}+1] {st}[{j}+1]={t} \
         local {mask}=({m}*{ma}+(({m}*{m})%{mm})*{mb}+{mc})%256 \
         {enc}[{m}]={bx}(({enc}[{m}]-{m})%256,{mask}) \
         {enc}[{m}]={bx}({enc}[{m}],{st}[({st}[{i}+1]+{st}[{j}+1])%256+1]) end \
         local {win}={cr}(4096,0) local {wp}=1 local {parts2}={{}} local {pn}=0 local {buf}={cr}(2048,0) local {bn}=0 \
         local function {emit}({byte}) {bn}={bn}+1 {buf}[{bn}]={byte} if {bn}==2048 then {pn}={pn}+1 {parts2}[{pn}]={cb}({unp}({buf},1,{bn})) {bn}=0 end end \
         local {q}=1 \
         while {q}<={en} do \
         local {ctrl}={enc}[{q}] {q}={q}+1 local {m}=1 \
         for {bit}=0,7 do if {q}>{en} then break end \
         if {fl}({ctrl}/{m})%2==1 then \
         local {byte}={enc}[{q}] {q}={q}+1 {win}[{wp}]={byte} {wp}={wp}%4096+1 {emit}({byte}) \
         else \
         local {lo}={enc}[{q}] local {hi}={enc}[{q}+1] {q}={q}+2 \
         local {v}={lo}+{hi}*256 local {dist}={fl}({v}/16)+1 local {ln}={v}%16+3 \
         for {x}=1,{ln} do local {idx}=({wp}-{dist}-1)%4096+1 local {byte}={win}[{idx}] {win}[{wp}]={byte} {wp}={wp}%4096+1 {emit}({byte}) end \
         end {m}={m}*2 end end \
         if {bn}>0 then {pn}={pn}+1 {parts2}[{pn}]={cb}({unp}({buf},1,{bn})) end \
         return {tc}({parts2}) end ",
        kadata = join_u8(&ka),
        kbdata = join_u8(&kb),
    );

    if selftest {
        let _ = write!(
            out,
            "local {src}={dc}() local {h}=0 for {i}=1,#{src} do {h}=({h}*131+{sb}({src},{i}))%2147483647 end print(#{src},{h})"
        );
    } else {
        let exp_len = payload.len();
        let exp_hash = rolling_hash(payload);
        let _ = write!(
            out,
            "local {src}={dc}() if #{src}~={exp_len} then error(\"integrity\") end local {h}=0 for {i}=1,#{src} do {h}=({h}*131+{sb}({src},{i}))%2147483647 end if {h}~={exp_hash} then error(\"integrity\") end local {fn_n},{err}={ld}({src}) if not {fn_n} then error({err}) end return {fn_n}(...)"
        );
    }
    out
}

pub fn wrap_stages(payload: &[u8], rng: &mut impl Rng, stages: usize, selftest: bool) -> String {
    if stages == 0 {
        if selftest {
            return format!("print({},{})", payload.len(), rolling_hash(payload));
        }
        return String::from_utf8_lossy(payload).into_owned();
    }
    let mut cur = wrap_single_stage(payload, rng, selftest);
    for _ in 1..stages {
        cur = wrap_single_stage(cur.as_bytes(), rng, false);
    }
    cur
}

/// Build a server-staged AEAD pack:
/// - Compresses `stage1_payload` with LZ77 and splits into `chunk_size` chunks.
/// - For each chunk `ci` (1..=N):
///   - `chunk_key = HKDF-SHA256(pack_key, token, ci.to_be_bytes())`
///   - `aad = "{pack_id}:{ci}"`
///   - Encrypts with `ChaCha20-Poly1305` (random 96-bit nonce, 128-bit tag), base64url encoded.
/// - Emits a hardened Stage 0 Luau loader with RFC 6234 SHA-256 + RFC 5869 HKDF-SHA256 +
///   RFC 8439 ChaCha20-Poly1305 AEAD verification (exact 10x13-bit Poly1305 limbs) + LZ77 +
///   rolling hash integrity check, wrapped in a client hardening layer.
pub fn build_aead_staged_pack(
    stage1_payload: &[u8],
    pack_id: &str,
    token: &str,
    pack_key: &[u8; 32],
    base_url: &str,
    chunk_size: usize,
    rng: &mut (impl Rng + RngCore),
) -> Result<(String, Vec<String>), CryptoError> {
    let packed = lz_compress(stage1_payload);
    let raw_chunks: Vec<&[u8]> = if packed.is_empty() {
        vec![&[]]
    } else {
        packed.chunks(chunk_size.max(64)).collect()
    };

    let mut enc_chunks = Vec::with_capacity(raw_chunks.len());
    for (idx, chunk) in raw_chunks.iter().enumerate() {
        let ci = (idx + 1) as u32;
        let ckey = derive_chunk_key(pack_key, token, ci);
        let aad = chunk_aad(pack_id, ci);
        let blob = aead_encrypt(&*ckey, &aad, chunk, rng)?;
        enc_chunks.push(b64url_encode(&blob));
    }

    let mut ka = [0u8; 32];
    rng.fill_bytes(&mut ka);
    let kc: u8 = rng.gen();
    let mut kb = [0u8; 32];
    for i in 0..32 {
        kb[i] = pack_key[i].wrapping_sub(ka[i]).wrapping_sub(kc);
    }

    let ka_s = ka.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    let kb_s = kb.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    let base = base_url.trim_end_matches('/');
    let exp_len = stage1_payload.len();
    let exp_hash = rolling_hash(stage1_payload);
    let nch = enc_chunks.len();

    // Pure-Luau RFC 6234 SHA-256 + RFC 5869 HKDF-SHA256 + RFC 8439 ChaCha20-Poly1305 AEAD
    let inner_stage0 = format!(
        r#"local sb,cb,tc,unp,cr,fl,ld=string.byte,string.char,table.concat,table.unpack,table.create,math.floor,(loadstring or load)
local bx,ba,bo,bn,rr,lr,rs,ls=bit32.bxor,bit32.band,bit32.bor,bit32.bnot,bit32.rrotate,bit32.lrotate,bit32.rshift,bit32.lshift
local ka={{{ka_s}}} local kb={{{kb_s}}} local kc={kc}
local tok="{token}" local pid="{pack_id}" local base="{base}" local nch={nch}
local pk=cr(32,0) for i=1,32 do pk[i]=(ka[i]+kb[i]+kc)%256 end
local b64a="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
local lut=cr(256,0) for i=1,64 do lut[sb(b64a,i)]=i-1 end
local function b64d(s)
local n=#s local o=cr(fl(n*3/4)+3,0) local on=0 local p=1
while p<=n do
local c1=lut[sb(s,p)] or 0 local c2=lut[sb(s,p+1)] or 0 local c3=lut[sb(s,p+2)] or 0 local c4=lut[sb(s,p+3)] or 0
local rem=n-p+1
on=on+1 o[on]=(c1*4+fl(c2/16))%256
if rem>=3 then on=on+1 o[on]=((c2%16)*16+fl(c3/4))%256 end
if rem>=4 then on=on+1 o[on]=((c3%4)*64+c4)%256 end
p=p+4 end
return o,on end
local K={{0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2}}
local function sha256(m,ml)
local h0,h1,h2,h3,h4,h5,h6,h7=0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19
local p={{}} for i=1,ml do p[i]=m[i] end
p[ml+1]=0x80 local pl=ml+1
while pl%64~=56 do pl=pl+1 p[pl]=0 end
local bl=ml*8
for i=7,0,-1 do pl=pl+1 p[pl]=fl(bl/(2^(i*8)))%256 end
local w=cr(64,0)
for off=1,pl,64 do
for i=1,16 do local j=off+(i-1)*4 w[i]=p[j]*16777216+p[j+1]*65536+p[j+2]*256+p[j+3] end
for i=17,64 do
local s0=bx(rr(w[i-15],7),rr(w[i-15],18),rs(w[i-15],3))
local s1=bx(rr(w[i-2],17),rr(w[i-2],19),rs(w[i-2],10))
w[i]=(w[i-16]+s0+w[i-7]+s1)%4294967296 end
local a,b,c,d,e,f,g,h=h0,h1,h2,h3,h4,h5,h6,h7
for i=1,64 do
local S1=bx(rr(e,6),rr(e,11),rr(e,25))
local ch=bx(ba(e,f),ba(bn(e),g))
local t1=(h+S1+ch+K[i]+w[i])%4294967296
local S0=bx(rr(a,2),rr(a,13),rr(a,22))
local mj=bx(ba(a,b),ba(a,c),ba(b,c))
local t2=(S0+mj)%4294967296
h=g g=f f=e e=(d+t1)%4294967296 d=c c=b b=a a=(t1+t2)%4294967296 end
h0=(h0+a)%4294967296 h1=(h1+b)%4294967296 h2=(h2+c)%4294967296 h3=(h3+d)%4294967296
h4=(h4+e)%4294967296 h5=(h5+f)%4294967296 h6=(h6+g)%4294967296 h7=(h7+h)%4294967296 end
local H={{h0,h1,h2,h3,h4,h5,h6,h7}} local out=cr(32,0) local oi=0
for i=1,8 do local v=H[i] out[oi+1]=rs(v,24) out[oi+2]=ba(rs(v,16),255) out[oi+3]=ba(rs(v,8),255) out[oi+4]=ba(v,255) oi=oi+4 end
return out end
local function hmac(k,kl,m,ml)
if kl>64 then k=sha256(k,kl) kl=32 end
local ip=cr(64+ml,0) local op=cr(96,0)
for i=1,64 do local kb2=(i<=kl)and k[i] or 0 ip[i]=bx(kb2,0x36) op[i]=bx(kb2,0x5c) end
for i=1,ml do ip[64+i]=m[i] end
local inn=sha256(ip,64+ml)
for i=1,32 do op[64+i]=inn[i] end
return sha256(op,96) end
local function hkdf32(salt,sl,ikm,il,info,infl)
local prk=hmac(salt,sl,ikm,il)
local msg=cr(infl+1,0) for i=1,infl do msg[i]=info[i] end msg[infl+1]=1
return hmac(prk,32,msg,infl+1) end
local function u32le(t,i) return t[i]+t[i+1]*256+t[i+2]*65536+t[i+3]*16777216 end
local function cc20blk(key,ctr,nc)
local st={{0x61707865,0x3320646e,0x79622d32,0x6b206574,
u32le(key,1),u32le(key,5),u32le(key,9),u32le(key,13),
u32le(key,17),u32le(key,21),u32le(key,25),u32le(key,29),
ctr,u32le(nc,1),u32le(nc,5),u32le(nc,9)}}
local x=cr(16,0) for i=1,16 do x[i]=st[i] end
local function qr(a,b,c,d)
x[a]=(x[a]+x[b])%4294967296 x[d]=lr(bx(x[d],x[a]),16)
x[c]=(x[c]+x[d])%4294967296 x[b]=lr(bx(x[b],x[c]),12)
x[a]=(x[a]+x[b])%4294967296 x[d]=lr(bx(x[d],x[a]),8)
x[c]=(x[c]+x[d])%4294967296 x[b]=lr(bx(x[b],x[c]),7) end
for _=1,10 do
qr(1,5,9,13) qr(2,6,10,14) qr(3,7,11,15) qr(4,8,12,16)
qr(1,6,11,16) qr(2,7,12,13) qr(3,8,9,14) qr(4,5,10,15) end
local out=cr(64,0) local oi=0
for i=1,16 do local v=(x[i]+st[i])%4294967296 out[oi+1]=ba(v,255) out[oi+2]=ba(rs(v,8),255) out[oi+3]=ba(rs(v,16),255) out[oi+4]=rs(v,24) oi=oi+4 end
return out end
local function to13(b,bl,hib)
local L=cr(10,0) local acc=0 local bits=0 local li=1
for i=1,bl do
acc=acc+b[i]*(2^bits) bits=bits+8
while bits>=13 do L[li]=acc%8192 acc=fl(acc/8192) bits=bits-13 li=li+1 end end
if hib then acc=acc+2^bits bits=bits+1 end
if bits>0 and li<=10 then L[li]=acc%8192 end
return L end
local function poly1305(otk,m,ml)
local rb=cr(16,0) for i=1,16 do rb[i]=otk[i] end
rb[4]=ba(rb[4],15) rb[8]=ba(rb[8],15) rb[12]=ba(rb[12],15) rb[16]=ba(rb[16],15)
rb[5]=ba(rb[5],252) rb[9]=ba(rb[9],252) rb[13]=ba(rb[13],252)
local r=to13(rb,16,false)
local h=cr(10,0)
local off=1
while off<=ml do
local bl=ml-off+1 if bl>16 then bl=16 end
local blk=cr(bl,0) for i=1,bl do blk[i]=m[off+i-1] end
local nL=to13(blk,bl,true)
for i=1,10 do h[i]=h[i]+nL[i] end
local d=cr(10,0)
for i=1,10 do
local sum=0
for j=1,10 do
local k=i-j+1
if k>=1 then sum=sum+h[j]*r[k] else sum=sum+h[j]*r[k+10]*5 end end
d[i]=sum end
local c=0
for i=1,10 do local v=d[i]+c h[i]=v%8192 c=fl(v/8192) end
h[1]=h[1]+c*5
local c2=fl(h[1]/8192) h[1]=h[1]%8192 h[2]=h[2]+c2
off=off+bl end
local c=0
for i=1,10 do local v=h[i]+c h[i]=v%8192 c=fl(v/8192) end
h[1]=h[1]+c*5
c=0 for i=1,10 do local v=h[i]+c h[i]=v%8192 c=fl(v/8192) end
local g=cr(10,0) local cg=5
for i=1,10 do local v=h[i]+cg g[i]=v%8192 cg=fl(v/8192) end
if cg>=1 then for i=1,10 do h[i]=g[i] end end
local out=cr(16,0) local acc=0 local bits=0 local oi=1
for i=1,10 do
acc=acc+h[i]*(2^bits) bits=bits+13
while bits>=8 and oi<=16 do out[oi]=acc%256 acc=fl(acc/256) bits=bits-8 oi=oi+1 end end
local carry=0
for i=1,16 do local v=out[i]+otk[16+i]+carry out[i]=v%256 carry=fl(v/256) end
return out end
local function aead_dec(key,aad_s,blob,blen)
if blen<28 then error("aead") end
local nc=cr(12,0) for i=1,12 do nc[i]=blob[i] end
local clen=blen-28
local alen=#aad_s
local apad=(16-(alen%16))%16 local cpad=(16-(clen%16))%16
local mlen=alen+apad+clen+cpad+16
local macm=cr(mlen,0) local mp=0
for i=1,alen do mp=mp+1 macm[mp]=sb(aad_s,i) end
mp=mp+apad
for i=1,clen do mp=mp+1 macm[mp]=blob[12+i] end
mp=mp+cpad
local function put64(v) for i=0,7 do mp=mp+1 macm[mp]=fl(v/(2^(i*8)))%256 end end
put64(alen) put64(clen)
local otk=cc20blk(key,0,nc)
local tag=poly1305(otk,macm,mlen)
local diff=0 for i=1,16 do diff=bo(diff,bx(tag[i],blob[12+clen+i])) end
if diff~=0 then error("aead") end
local pt=cr(clen,0) local ctr=1 local off=0
while off<clen do
local ks=cc20blk(key,ctr,nc) ctr=ctr+1
local rem=clen-off if rem>64 then rem=64 end
for i=1,rem do pt[off+i]=bx(blob[12+off+i],ks[i]) end
off=off+rem end
return pt,clen end
local tokb=cr(#tok,0) for i=1,#tok do tokb[i]=sb(tok,i) end
local dec_all={{}} local dan=0
for ci=1,nch do
local raw_c=game:HttpGet(base.."/chunk/"..tok.."/"..tostring(ci),true)
local blob,blen=b64d(raw_c)
local info={{fl(ci/16777216)%256,fl(ci/65536)%256,fl(ci/256)%256,ci%256}}
local ckey=hkdf32(tokb,#tok,pk,32,info,4)
local pt,ptl=aead_dec(ckey,pid..":"..tostring(ci),blob,blen)
for i=1,ptl do dan=dan+1 dec_all[dan]=pt[i] end end
local win=cr(4096,0) local wp=1 local parts2={{}} local pn=0 local buf=cr(2048,0) local bn=0
local function emit(byte) bn=bn+1 buf[bn]=byte if bn==2048 then pn=pn+1 parts2[pn]=cb(unp(buf,1,bn)) bn=0 end end
local q=1 while q<=dan do local ctrl=dec_all[q] q=q+1 local m=1
for bit=0,7 do if q>dan then break end
if fl(ctrl/m)%2==1 then local byte=dec_all[q] q=q+1 win[wp]=byte wp=wp%4096+1 emit(byte)
else local lo=dec_all[q] local hi=dec_all[q+1] q=q+2 local v=lo+hi*256 local dist=fl(v/16)+1 local ln=v%16+3
for x=1,ln do local idx=(wp-dist-1)%4096+1 local byte=win[idx] win[wp]=byte wp=wp%4096+1 emit(byte) end end m=m*2 end end
if bn>0 then pn=pn+1 parts2[pn]=cb(unp(buf,1,bn)) end
local src=tc(parts2)
if #src~={exp_len} then error("integrity") end
local h=0 for i=1,#src do h=(h*131+sb(src,i))%2147483647 end
if h~={exp_hash} then error("integrity") end
local fn,err=ld(src) if not fn then error(err) end return fn(...)"#
    );

    let stage0 = wrap_single_stage(inner_stage0.as_bytes(), rng, false);
    Ok((stage0, enc_chunks))
}
