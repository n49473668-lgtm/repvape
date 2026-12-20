//! Minified Luau VM runtime generator (closure-dispatched, flattened state-machine loop,
//! weak-table lazy string cache, per-instruction xorshift decryption, un-sandboxed env).

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use rand::seq::SliceRandom;
use rand::Rng;

use crate::compiler::{OpCode, ALL_OPCODES};
use crate::protector::{ProtectedConst, ProtectedProgram, ProtectedProto};

const RESERVED_NAMES: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "goto", "continue",
    // Internal short locals inside runtime helpers/handlers
    "i", "j", "k", "n", "s", "t", "u", "v", "x", "c", "e", "r", "p", "a", "b", "R", "F", "fn",
    "pk", "va", "vr", "kp", "st", "pc", "op", "pr", "lo", "hi", "nr", "bn", "pn", "il", "ix", "vn",
    "cs", "i0", "k0", "k1", "k2", "k3", "env", "uvs", "ouv", "uvd", "nuv", "cuv", "res", "buf",
    "out", "stp", "nxt", "lim", "off", "arr", "elo", "ehi", "exp", "npar", "narg", "code", "sign",
    "mant", "from", "slot", "ncode", "pseed",
];

fn gen_names(rng: &mut impl Rng, keys: &[&str]) -> HashMap<&'static str, String> {
    let reserved: HashSet<&str> = RESERVED_NAMES.iter().copied().collect();
    let mut pool = Vec::new();
    for ch in b'a'..=b'z' {
        let s = (ch as char).to_string();
        if !reserved.contains(s.as_str()) {
            pool.push(s);
        }
    }
    for a in b'a'..=b'z' {
        for b in b"0123456789xyzqk" {
            let s = format!("{}{}", a as char, *b as char);
            if !reserved.contains(s.as_str()) {
                pool.push(s);
            }
        }
    }
    pool.shuffle(rng);
    let mut map = HashMap::new();
    for (i, &k) in keys.iter().enumerate() {
        // SAFETY: keys is a fixed static slice
        let sk: &'static str = match k {
            "bxor" => "bxor",
            "lsh" => "lsh",
            "rsh" => "rsh",
            "band" => "band",
            "ldexp" => "ldexp",
            "floor" => "floor",
            "char" => "char",
            "tconc" => "tconc",
            "tunp" => "tunp",
            "tcr" => "tcr",
            "sel" => "sel",
            "tonum" => "tonum",
            "setmt" => "setmt",
            "xs" => "xs",
            "dec_num" => "dec_num",
            "dec_str" => "dec_str",
            "scache" => "scache",
            "kget" => "kget",
            "ord" => "ord",
            "hlist" => "hlist",
            "disp" => "disp",
            "vm_run" => "vm_run",
            "root" => "root",
            "env" => "env",
            "close_uv" => "close_uv",
            "get_uv" => "get_uv",
            "set_uv" => "set_uv",
            "open_uv" => "open_uv",
            "F" => "F",
            "R" => "R",
            "a" => "a",
            "b" => "b",
            "c" => "c",
            _ => unreachable!(),
        };
        map.insert(sk, pool[i].clone());
    }
    map
}

fn serialize_proto(p: &ProtectedProto, out: &mut String) {
    let _ = write!(
        out,
        "{{{},{},{},{},{{",
        p.proto_seed,
        p.num_params,
        u32::from(p.is_vararg),
        p.max_reg
    );
    for (i, v) in p.enc_code.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{v}");
    }
    out.push_str("},{");
    for (i, c) in p.enc_constants.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match c {
            ProtectedConst::Num(elo, ehi) => {
                let _ = write!(out, "{{0,{elo},{ehi}}}");
            }
            ProtectedConst::Str(bytes) => {
                out.push_str("{1");
                for &b in bytes {
                    let _ = write!(out, ",{b}");
                }
                out.push('}');
            }
        }
    }
    out.push_str("},{");
    for (i, (il, ix)) in p.upvals.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{il},{ix}");
    }
    out.push_str("},{");
    for (i, ch) in p.protos.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        serialize_proto(ch, out);
    }
    out.push_str("}}");
}

pub fn generate_vm_luau(prog: &ProtectedProgram, rng: &mut impl Rng) -> String {
    let nm = gen_names(
        rng,
        &[
            "bxor", "lsh", "rsh", "band", "ldexp", "floor", "char", "tconc", "tunp", "tcr", "sel",
            "tonum", "setmt", "xs", "dec_num", "dec_str", "scache", "kget", "ord", "hlist", "disp",
            "vm_run", "root", "env", "close_uv", "get_uv", "set_uv", "open_uv", "F", "R", "a", "b",
            "c",
        ],
    );

    let (s_fetch, s_decode, s_dispatch, s_ret) = prog.state_ids;
    let f = &nm["F"];
    let r = &nm["R"];
    let a = &nm["a"];
    let b = &nm["b"];
    let c = &nm["c"];
    let kget = &nm["kget"];
    let tunp = &nm["tunp"];
    let sel = &nm["sel"];
    let tonum = &nm["tonum"];
    let floor = &nm["floor"];
    let vm_run = &nm["vm_run"];
    let close_uv = &nm["close_uv"];
    let open_uv = &nm["open_uv"];
    let get_uv = &nm["get_uv"];
    let set_uv = &nm["set_uv"];

    let handler_for = |op: OpCode| -> String {
        match op {
            OpCode::LoadK => format!("function({f},{a},{b}){f}[1][{a}]={kget}({f}[8],{b})end"),
            OpCode::LoadBool => format!(
                "function({f},{a},{b},{c}){f}[1][{a}]=({b}~=0)if {c}~=0 then {f}[2]={f}[2]+1 end end"
            ),
            OpCode::LoadNil => {
                format!("function({f},{a},{b})local {r}={f}[1]for i={a},{a}+{b} do {r}[i]=nil end end")
            }
            OpCode::Move | OpCode::GetLocal | OpCode::SetLocal => {
                format!("function({f},{a},{b}){f}[1][{a}]={f}[1][{b}]end")
            }
            OpCode::GetUpval => {
                format!("function({f},{a},{b}){f}[1][{a}]={get_uv}({f}[5][{b}])end")
            }
            OpCode::SetUpval => {
                format!("function({f},{a},{b}){set_uv}({f}[5][{b}],{f}[1][{a}])end")
            }
            OpCode::NewTable => format!("function({f},{a}){f}[1][{a}]={{}}end"),
            OpCode::GetTable => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}][{r}[{c}]]end")
            }
            OpCode::SetTable => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}][{r}[{b}]]={r}[{c}]end")
            }
            OpCode::Add => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}]+{r}[{c}]end")
            }
            OpCode::Sub => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}]-{r}[{c}]end")
            }
            OpCode::Mul => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}]*{r}[{c}]end")
            }
            OpCode::Div => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}]/{r}[{c}]end")
            }
            OpCode::IDiv => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={floor}({r}[{b}]/{r}[{c}])end"
            ),
            OpCode::Mod => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}]%{r}[{c}]end")
            }
            OpCode::Pow => {
                format!("function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]={r}[{b}]^{r}[{c}]end")
            }
            OpCode::Unm => format!("function({f},{a},{b})local {r}={f}[1]{r}[{a}]=-{r}[{b}]end"),
            OpCode::Not => {
                format!("function({f},{a},{b})local {r}={f}[1]{r}[{a}]=not {r}[{b}]end")
            }
            OpCode::Len => format!("function({f},{a},{b})local {r}={f}[1]{r}[{a}]=#{r}[{b}]end"),
            OpCode::Concat => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]local v={r}[{c}]for i={c}-1,{b},-1 do v={r}[i]..v end {r}[{a}]=v end"
            ),
            OpCode::Eq => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]=({r}[{b}]=={r}[{c}])end"
            ),
            OpCode::Lt => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]=({r}[{b}]<{r}[{c}])end"
            ),
            OpCode::Le => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]{r}[{a}]=({r}[{b}]<={r}[{c}])end"
            ),
            OpCode::Jmp => format!("function({f},{a},{b}){f}[2]={b} end"),
            OpCode::JmpIf => format!("function({f},{a},{b})if {f}[1][{a}]then {f}[2]={b} end end"),
            OpCode::JmpIfNot => {
                format!("function({f},{a},{b})if not {f}[1][{a}]then {f}[2]={b} end end")
            }
            OpCode::Call => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]local fn={r}[{a}]local narg=({b}==0)and({f}[3]-{a})or({b}-1)local function pk(...)return {{n={sel}('#',...),...}}end local res=pk(fn({tunp}({r},{a}+1,{a}+narg)))if {c}==0 then for i=1,res.n do {r}[{a}+i-1]=res[i]end {f}[3]={a}+res.n-1 else local nr={c}-1 for i=1,nr do {r}[{a}+i-1]=res[i]end end end"
            ),
            OpCode::TailCall => format!(
                "function({f},{a},{b})local {r}={f}[1]local fn={r}[{a}]local narg=({b}==0)and({f}[3]-{a})or({b}-1)local function pk(...)return {{n={sel}('#',...),...}}end local res=pk(fn({tunp}({r},{a}+1,{a}+narg))){f}[11]=res {f}[12]=res.n {f}[10]={s_ret} end"
            ),
            OpCode::Return => format!(
                "function({f},{a},{b})local {r}={f}[1]if {b}==1 then {f}[11]={{}}{f}[12]=0 else local n=({b}==0)and({f}[3]-{a}+1)or({b}-1)local t={{}}for i=1,n do t[i]={r}[{a}+i-1]end {f}[11]=t {f}[12]=n end {f}[10]={s_ret} end"
            ),
            OpCode::ForInit => format!(
                "function({f},{a},{b})local {r}={f}[1]local i0={tonum}({r}[{a}])local lim={tonum}({r}[{a}+1])local stp={tonum}({r}[{a}+2]){r}[{a}]=i0 {r}[{a}+1]=lim {r}[{a}+2]=stp if(stp>0 and i0>lim)or(stp<=0 and i0<lim)then {f}[2]={b} else {r}[{a}+3]=i0 end end"
            ),
            OpCode::ForLoop => format!(
                "function({f},{a},{b})local {r}={f}[1]local stp={r}[{a}+2]local nxt={r}[{a}]+stp {r}[{a}]=nxt if(stp>0 and nxt<={r}[{a}+1])or(stp<=0 and nxt>={r}[{a}+1])then {r}[{a}+3]=nxt {f}[2]={b} end end"
            ),
            OpCode::TForCall => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]local function pk(...)return {{n={sel}('#',...),...}}end local res=pk({r}[{a}]({r}[{a}+1],{r}[{a}+2]))for i=1,{c} do {r}[{a}+2+i]=res[i]end end"
            ),
            OpCode::TForLoop => format!(
                "function({f},{a},{b})local {r}={f}[1]if {r}[{a}+3]~=nil then {r}[{a}+2]={r}[{a}+3]{f}[2]={b} end end"
            ),
            OpCode::Closure => format!(
                "function({f},{a},{b})local kp={f}[9][{b}]local uvd=kp[7]local nuv=#uvd/2 local cuv={{}}for i=1,nuv do local il=uvd[i*2-1]local ix=uvd[i*2]if il==1 then cuv[i]={open_uv}({f}[4],{f}[1],ix)else cuv[i]={f}[5][ix]end end local env={f}[7]{f}[1][{a}]=function(...)return {vm_run}(kp,env,cuv,...)end end"
            ),
            OpCode::Vararg => format!(
                "function({f},{a},{b})local {r}={f}[1]local va={f}[6]if {b}==0 then for i=1,va.n do {r}[{a}+i-1]=va[i]end {f}[3]={a}+va.n-1 else local n={b}-1 for i=1,n do {r}[{a}+i-1]=va[i]end end end"
            ),
            OpCode::GetGlobal => {
                format!("function({f},{a},{b}){f}[1][{a}]={f}[7][{kget}({f}[8],{b})]end")
            }
            OpCode::SetGlobal => {
                format!("function({f},{a},{b}){f}[7][{kget}({f}[8],{b})]={f}[1][{a}]end")
            }
            OpCode::SetList => format!(
                "function({f},{a},{b},{c})local {r}={f}[1]local t={r}[{a}]local n=({b}==0)and({f}[3]-{a})or {b} local off=({c}-1)*50 for i=1,n do t[off+i]={r}[{a}+i]end end"
            ),
            OpCode::Close => format!("function({f},{a}){close_uv}({f}[4],{a})end"),
        }
    };

    let mut emit_order: Vec<usize> = (0..ALL_OPCODES.len()).collect();
    emit_order.shuffle(rng);
    let ord_mask: u32 = rng.gen_range(17..240);

    let mut hlist_s = String::new();
    let mut ord_s = String::new();
    for (idx, &canon_id) in emit_order.iter().enumerate() {
        if idx > 0 {
            hlist_s.push(',');
            ord_s.push(',');
        }
        hlist_s.push_str(&handler_for(ALL_OPCODES[canon_id]));
        let shuf_id = prog.op_perm[canon_id];
        let _ = write!(ord_s, "{}", shuf_id ^ ord_mask);
    }

    let mut root_s = String::new();
    serialize_proto(&prog.root, &mut root_s);

    let bxor = &nm["bxor"];
    let lsh = &nm["lsh"];
    let rsh = &nm["rsh"];
    let band = &nm["band"];
    let ldexp = &nm["ldexp"];
    let char_fn = &nm["char"];
    let tconc = &nm["tconc"];
    let tcr = &nm["tcr"];
    let setmt = &nm["setmt"];
    let xs = &nm["xs"];
    let dec_num = &nm["dec_num"];
    let dec_str = &nm["dec_str"];
    let scache = &nm["scache"];
    let ord = &nm["ord"];
    let hlist = &nm["hlist"];
    let disp = &nm["disp"];
    let root = &nm["root"];
    let env = &nm["env"];

    format!(
        "local {bxor},{lsh},{rsh},{band}=bit32.bxor,bit32.lshift,bit32.rshift,bit32.band \
         local {ldexp},{floor}=math.ldexp,math.floor \
         local {char_fn},{tconc},{tunp},{tcr}=string.char,table.concat,table.unpack,table.create \
         local {sel},{tonum},{setmt}=select,tonumber,setmetatable \
         local function {xs}(x)if x==0 then x=1 end x={bxor}(x,{lsh}(x,13))x={bxor}(x,{rsh}(x,17))x={bxor}(x,{lsh}(x,5))return x end \
         local function {dec_num}(elo,ehi,ix)local s={bxor}({num_seed},(ix*3266489917)%4294967296)local k0={xs}(s)local k1={xs}(k0)local lo={bxor}(elo,k0)local hi={bxor}(ehi,k1)local sign=({rsh}(hi,31)==1)and -1 or 1 local exp={band}({rsh}(hi,20),2047)local mant={band}(hi,1048575)*4294967296+lo if exp==0 then if mant==0 then return sign*0 end return sign*{ldexp}(mant,-1074)elseif exp==2047 then if mant==0 then return sign*(1/0)else return 0/0 end end return sign*{ldexp}(4503599627370496+mant,exp-1075)end \
         local {scache}={setmt}({{}},{{__mode='v'}}) \
         local function {dec_str}(arr,ix)local c={scache}[arr]if c~=nil then return c end local n=#arr-1 if n==0 then {scache}[arr]='' return '' end local s={bxor}({str_seed},(ix*2246822519)%4294967296)local buf={tcr}(n)local out={{}}local bn=0 local pn=0 for i=1,n do s={xs}(s)bn=bn+1 buf[bn]={bxor}(arr[i+1],{band}(s,255))if bn==2048 then pn=pn+1 out[pn]={char_fn}({tunp}(buf,1,bn))bn=0 end end if bn>0 then pn=pn+1 out[pn]={char_fn}({tunp}(buf,1,bn))end local r={tconc}(out){scache}[arr]=r return r end \
         local function {kget}(cs,ix)local e=cs[ix]if e[1]==0 then if e[4]==nil then e[4]={dec_num}(e[2],e[3],ix)end return e[4]end return {dec_str}(e,ix)end \
         local function {open_uv}(ouv,R,slot)local u=ouv[slot]if not u then u={{R,slot}}ouv[slot]=u end return u end \
         local function {close_uv}(ouv,from)for k,u in pairs(ouv)do if k>=from then u[1]=u[1][u[2]]u[2]=nil ouv[k]=nil end end end \
         local function {get_uv}(u)if u[2]then return u[1][u[2]]end return u[1]end \
         local function {set_uv}(u,v)if u[2]then u[1][u[2]]=v else u[1]=v end end \
         local {vm_run} \
         local {ord}={{{ord_s}}} \
         local {hlist}={{{hlist_s}}} \
         local {disp}={{}} \
         for i=1,#{ord} do {disp}[{bxor}({ord}[i],{ord_mask})]={hlist}[i]end \
         {vm_run}=function(pr,env,uvs,...)local R={{}}local npar=pr[2]local va={{n={sel}('#',...),...}}for i=1,npar do R[i]=va[i]end local vr={{n=0}}if pr[3]==1 then local vn=va.n-npar if vn<0 then vn=0 end vr.n=vn for i=1,vn do vr[i]=va[npar+i]end end local ouv={{}}local F={{R,1,pr[4],ouv,uvs or {{}},vr,env,pr[6],pr[8],{s_fetch},nil,0}}local code=pr[5]local pseed=pr[1]local ncode=#code local op,a,b,c,off,k0,k1,k2,k3 while true do local st=F[10]if st=={s_fetch} then local pc=F[2]off=(pc-1)*4+1 if off>ncode then F[10]={s_ret} else local s={bxor}(pseed,(pc*2654435761)%4294967296)k0={xs}(s)k1={xs}(k0)k2={xs}(k1)k3={xs}(k2)F[10]={s_decode} end elseif st=={s_decode} then op={bxor}(code[off],k0)a={bxor}(code[off+1],k1)b={bxor}(code[off+2],k2)c={bxor}(code[off+3],k3)F[2]=F[2]+1 F[10]={s_dispatch} elseif st=={s_dispatch} then F[10]={s_fetch} {disp}[op](F,a,b,c)elseif st=={s_ret} then {close_uv}(ouv,1)if F[12]>0 then return {tunp}(F[11],1,F[12])end return end end end \
         local {root}={root_s} \
         local {env}=(getfenv and getfenv(1))or _G \
         return {vm_run}({root},{env},{{}},...)",
        num_seed = prog.num_seed,
        str_seed = prog.str_seed,
    )
}
