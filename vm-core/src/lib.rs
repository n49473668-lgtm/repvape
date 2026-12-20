//! `vm-core`: Pure-Rust Luau VM compiler, bytecode protector, AEAD packer, and Luau runtime generator.
//!
//! Zero filesystem or network I/O and `#![forbid(unsafe_code)]`, portable to native and WASM.

#![forbid(unsafe_code)]

pub mod ast;
pub mod compiler;
pub mod crypto;
pub mod lexer;
pub mod parser;
pub mod protector;
pub mod runtime;
pub mod wrapper;

use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;

use crate::compiler::compile_chunk;
use crate::lexer::LuauError;
use crate::parser::parse_luau;
use crate::protector::protect_program;
use crate::runtime::generate_vm_luau;
use crate::wrapper::{rolling_hash, wrap_stages};

#[derive(Debug, Clone)]
pub struct BuildStats {
    pub seed: u64,
    pub source_len: usize,
    pub source_hash: u64,
    pub program_len: usize,
    pub program_hash: u64,
    pub output_len: usize,
}

/// Compile Luau source into stage-1 protected VM Luau code (unwrapped).
pub fn compile_to_vm_stage1(source: &str, seed: u64) -> Result<(String, BuildStats), LuauError> {
    let mut rng = ChaCha20Rng::seed_from_u64(seed);
    let chunk = parse_luau(source)?;
    let proto = compile_chunk(&chunk)?;
    let protected = protect_program(&proto, &mut rng);
    let vm_code = generate_vm_luau(&protected, &mut rng);
    let src_bytes = source.as_bytes();
    let vm_bytes = vm_code.as_bytes();
    let stats = BuildStats {
        seed,
        source_len: src_bytes.len(),
        source_hash: rolling_hash(src_bytes),
        program_len: vm_bytes.len(),
        program_hash: rolling_hash(vm_bytes),
        output_len: vm_bytes.len(),
    };
    Ok((vm_code, stats))
}

/// Full client-side VM obfuscation pipeline (`--stages N`, `--selftest`).
pub fn obfuscate_luau(
    source_bytes: &[u8],
    seed: u64,
    stages: usize,
    selftest: bool,
) -> Result<(String, BuildStats), LuauError> {
    let mut rng = ChaCha20Rng::seed_from_u64(seed);
    let src_len = source_bytes.len();
    let src_hash = rolling_hash(source_bytes);

    if selftest {
        let wrapped = wrap_stages(source_bytes, &mut rng, stages, true);
        let stats = BuildStats {
            seed,
            source_len: src_len,
            source_hash: src_hash,
            program_len: src_len,
            program_hash: src_hash,
            output_len: wrapped.len(),
        };
        return Ok((wrapped, stats));
    }

    let source_text = std::str::from_utf8(source_bytes)
        .map_err(|_| LuauError::new("input is not valid UTF-8", 1, 1))?;
    let chunk = parse_luau(source_text)?;
    let proto = compile_chunk(&chunk)?;
    let protected = protect_program(&proto, &mut rng);
    let vm_code = generate_vm_luau(&protected, &mut rng);
    let vm_bytes = vm_code.as_bytes();
    let wrapped = wrap_stages(vm_bytes, &mut rng, stages, false);

    let stats = BuildStats {
        seed,
        source_len: src_len,
        source_hash: src_hash,
        program_len: vm_bytes.len(),
        program_hash: rolling_hash(vm_bytes),
        output_len: wrapped.len(),
    };
    Ok((wrapped, stats))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{aead_decrypt, aead_encrypt, chunk_aad, ct_eq, derive_chunk_key, derive_pack_key, hmac_hwid};
    use rand::Rng;

    #[test]
    fn test_parse_and_compile_core_features() {
        let src = r#"
            local x = 1
            for i = 1, 5 do
                if i == 2 then continue end
                x += i
            end
            local function f(a, ...)
                return a, ...
            end
            return f(x, 10, 20)
        "#;
        let (vm, stats) = compile_to_vm_stage1(src, 12345).expect("compile ok");
        assert!(!vm.is_empty());
        assert_eq!(stats.seed, 12345);
    }

    #[test]
    fn test_syntax_error_reports_line_and_col() {
        let err = parse_luau("local a = 1\nlocal b = @@@\n").unwrap_err();
        assert_eq!(err.line, 2);
        assert_eq!(err.col, 11);
    }

    #[test]
    fn test_aead_roundtrip_and_tamper() {
        let mut rng = ChaCha20Rng::seed_from_u64(99);
        let master = b"super-secret-master-key";
        let salt = [7u8; 32];
        let pack_key = derive_pack_key(master, &salt);
        let chunk_key = derive_chunk_key(&pack_key, "tok_abc", 1);
        let aad = chunk_aad("pk_123", 1);
        let pt = b"hello luau vm chunk payload";
        let mut blob = aead_encrypt(&chunk_key, &aad, pt, &mut rng).unwrap();

        let dec = aead_decrypt(&chunk_key, &aad, &blob).unwrap();
        assert_eq!(&*dec, pt);

        // Flip 1 bit in ciphertext -> must fail AEAD auth
        let mid = blob.len() / 2;
        blob[mid] ^= 0x01;
        assert!(aead_decrypt(&chunk_key, &aad, &blob).is_err());

        // Wrong AAD -> must fail
        let blob2 = aead_encrypt(&chunk_key, &aad, pt, &mut rng).unwrap();
        assert!(aead_decrypt(&chunk_key, &chunk_aad("pk_123", 2), &blob2).is_err());

        // HMAC HWID & constant-time compare
        let h1 = hmac_hwid(master, "HWID-1");
        let h2 = hmac_hwid(master, "HWID-1");
        let h3 = hmac_hwid(master, "HWID-2");
        assert!(ct_eq(&h1, &h2));
        assert!(!ct_eq(&h1, &h3));
    }

    #[test]
    fn test_parser_fuzz_no_panics() {
        let mut rng = ChaCha20Rng::seed_from_u64(0xC0FFEE);
        let tokens = [
            "local", "function", "end", "if", "then", "else", "elseif", "for", "in", "do",
            "while", "repeat", "until", "return", "break", "continue", "and", "or", "not",
            "true", "false", "nil", "a", "b", "1", "0xFF", "\"str\"", "`a{b}`", "(", ")",
            "{", "}", "[", "]", "=", "==", "~=", "+=", "..", "...", ":", "::", ",", ";", "+", "-",
            "/*", "@", "[[", "]]",
        ];
        // 400 random malformed token sequences must never panic
        for _ in 0..400 {
            let len = rng.gen_range(1..40);
            let mut s = String::new();
            for _ in 0..len {
                s.push_str(tokens[rng.gen_range(0..tokens.len())]);
                s.push(' ');
            }
            let _ = parse_luau(&s);
        }
        // Deep nesting must return Err cleanly, never stack overflow
        let deep = "(".repeat(400) + "1" + &")".repeat(400);
        assert!(parse_luau(&deep).is_err());
    }
}
