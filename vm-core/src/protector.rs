//! VM bytecode protector: opcode shuffling, 32-bit xorshift instruction stream encryption,
//! XOR-encoded string constants, and IEEE-754 encoded number constants.

use rand::seq::SliceRandom;
use rand::Rng;

use crate::compiler::{Constant, Proto, ALL_OPCODES};

#[inline]
pub fn xorshift32(mut x: u32) -> u32 {
    if x == 0 {
        x = 1;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    x
}

pub fn instr_keystream(proto_seed: u32, pc: u32) -> (u32, u32, u32, u32) {
    let mut s = proto_seed ^ pc.wrapping_mul(2654435761);
    if s == 0 {
        s = 1;
    }
    let k0 = xorshift32(s);
    let k1 = xorshift32(k0);
    let k2 = xorshift32(k1);
    let k3 = xorshift32(k2);
    (k0, k1, k2, k3)
}

pub fn str_keystream(str_seed: u32, const_idx: u32, len: usize) -> Vec<u8> {
    let mut s = str_seed ^ const_idx.wrapping_mul(2246822519);
    if s == 0 {
        s = 1;
    }
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        s = xorshift32(s);
        out.push((s & 0xFF) as u8);
    }
    out
}

pub fn encode_double_pair(val: f64, num_seed: u32, const_idx: u32) -> (u32, u32) {
    let bits = val.to_bits();
    let lo = (bits & 0xFFFF_FFFF) as u32;
    let hi = (bits >> 32) as u32;
    let mut s = num_seed ^ const_idx.wrapping_mul(3266489917);
    if s == 0 {
        s = 1;
    }
    let k0 = xorshift32(s);
    let k1 = xorshift32(k0);
    (lo ^ k0, hi ^ k1)
}

#[derive(Debug, Clone)]
pub enum ProtectedConst {
    Num(u32, u32),
    Str(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct ProtectedProto {
    pub proto_seed: u32,
    pub num_params: u32,
    pub is_vararg: bool,
    pub max_reg: u32,
    pub enc_code: Vec<u32>,
    pub enc_constants: Vec<ProtectedConst>,
    pub upvals: Vec<(u32, u32)>,
    pub protos: Vec<ProtectedProto>,
}

#[derive(Debug, Clone)]
pub struct ProtectedProgram {
    pub root: ProtectedProto,
    /// op_perm[canonical_id] = 1-based shuffled opcode ID
    pub op_perm: Vec<u32>,
    pub str_seed: u32,
    pub num_seed: u32,
    pub state_ids: (u32, u32, u32, u32),
}

pub fn protect_program(root: &Proto, rng: &mut impl Rng) -> ProtectedProgram {
    let n_ops = ALL_OPCODES.len();
    let mut op_perm: Vec<u32> = (1..=(n_ops as u32)).collect();
    op_perm.shuffle(rng);

    let str_seed: u32 = rng.gen_range(1..u32::MAX);
    let num_seed: u32 = rng.gen_range(1..u32::MAX);

    let mut state_pool: Vec<u32> = (10..999).collect();
    state_pool.shuffle(rng);
    let state_ids = (state_pool[0], state_pool[1], state_pool[2], state_pool[3]);

    fn protect_proto(
        p: &Proto,
        op_perm: &[u32],
        str_seed: u32,
        num_seed: u32,
        rng: &mut impl Rng,
    ) -> ProtectedProto {
        let pseed: u32 = rng.gen_range(1..u32::MAX);
        let mut enc_code = Vec::with_capacity(p.instructions.len() * 4);
        for (idx, &(op, a, b, c)) in p.instructions.iter().enumerate() {
            let pc = (idx + 1) as u32;
            let shuf_op = op_perm[op as usize];
            let (k0, k1, k2, k3) = instr_keystream(pseed, pc);
            enc_code.push(shuf_op ^ k0);
            enc_code.push(a ^ k1);
            enc_code.push(b ^ k2);
            enc_code.push(c ^ k3);
        }

        let mut enc_constants = Vec::with_capacity(p.constants.len());
        for (cidx, c) in p.constants.iter().enumerate() {
            let one_idx = (cidx + 1) as u32;
            match c {
                Constant::Num(v) => {
                    let (elo, ehi) = encode_double_pair(*v, num_seed, one_idx);
                    enc_constants.push(ProtectedConst::Num(elo, ehi));
                }
                Constant::Str(raw) => {
                    let ks = str_keystream(str_seed, one_idx, raw.len());
                    let xored = raw.iter().zip(ks.iter()).map(|(a, b)| a ^ b).collect();
                    enc_constants.push(ProtectedConst::Str(xored));
                }
            }
        }

        let protos = p
            .protos
            .iter()
            .map(|ch| protect_proto(ch, op_perm, str_seed, num_seed, rng))
            .collect();

        ProtectedProto {
            proto_seed: pseed,
            num_params: p.num_params,
            is_vararg: p.is_vararg,
            max_reg: p.max_reg,
            enc_code,
            enc_constants,
            upvals: p.upvals.clone(),
            protos,
        }
    }

    let protected_root = protect_proto(root, &op_perm, str_seed, num_seed, rng);
    ProtectedProgram {
        root: protected_root,
        op_perm,
        str_seed,
        num_seed,
        state_ids,
    }
}
