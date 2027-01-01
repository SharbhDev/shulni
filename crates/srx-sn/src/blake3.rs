//! Pure-Rust zero-dependency `BLAKE3` hasher for the Shulni `content store` (`RFC-H4`).
//!
//! Ported from `crates/sn-site/src/pages_deploy.rs` with zero external crates and
//! `#![forbid(unsafe_code)]`.

const BLAKE3_IV: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

const BLOCK_LEN: usize = 64;
const CHUNK_LEN: usize = 1024;
const CHUNK_START: u32 = 1;
const CHUNK_END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;

#[derive(Clone, Copy)]
struct Output {
    input_cv: [u32; 8],
    block_words: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    fn chaining_value(self) -> [u32; 8] {
        let out = compress(
            &self.input_cv,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags,
        );
        [
            out[0], out[1], out[2], out[3], out[4], out[5], out[6], out[7],
        ]
    }

    fn root_hash_bytes(self) -> [u8; 32] {
        let out = compress(
            &self.input_cv,
            &self.block_words,
            0,
            self.block_len,
            self.flags | ROOT,
        );
        let mut bytes = [0u8; 32];
        for (i, word) in out[..8].iter().enumerate() {
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }
}

#[inline]
fn g(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

fn round_fn(state: &mut [u32; 16], m: &[u32; 16]) {
    g(state, 0, 4, 8, 12, m[0], m[1]);
    g(state, 1, 5, 9, 13, m[2], m[3]);
    g(state, 2, 6, 10, 14, m[4], m[5]);
    g(state, 3, 7, 11, 15, m[6], m[7]);
    g(state, 0, 5, 10, 15, m[8], m[9]);
    g(state, 1, 6, 11, 12, m[10], m[11]);
    g(state, 2, 7, 8, 13, m[12], m[13]);
    g(state, 3, 4, 9, 14, m[14], m[15]);
}

fn permute(m: &mut [u32; 16]) {
    let mut next = [0u32; 16];
    for (i, &src) in MSG_PERMUTATION.iter().enumerate() {
        next[i] = m[src];
    }
    *m = next;
}

fn compress(
    cv: &[u32; 8],
    block_words: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        BLAKE3_IV[0],
        BLAKE3_IV[1],
        BLAKE3_IV[2],
        BLAKE3_IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    let mut m = *block_words;
    for r in 0..7 {
        round_fn(&mut state, &m);
        if r < 6 {
            permute(&mut m);
        }
    }
    for i in 0..8 {
        state[i] ^= state[i + 8];
        state[i + 8] ^= cv[i];
    }
    state
}

fn words_from_block(block: &[u8]) -> [u32; 16] {
    let mut words = [0u32; 16];
    for (i, word) in words.iter_mut().enumerate() {
        let start = i * 4;
        if start < block.len() {
            let mut buf = [0u8; 4];
            let copy_len = (block.len() - start).min(4);
            buf[..copy_len].copy_from_slice(&block[start..start + copy_len]);
            *word = u32::from_le_bytes(buf);
        }
    }
    words
}

fn parent_output(left_cv: [u32; 8], right_cv: [u32; 8]) -> Output {
    let mut block_words = [0u32; 16];
    block_words[..8].copy_from_slice(&left_cv);
    block_words[8..].copy_from_slice(&right_cv);
    Output {
        input_cv: BLAKE3_IV,
        block_words,
        counter: 0,
        block_len: BLOCK_LEN as u32,
        flags: PARENT,
    }
}

fn chunk_output(chunk: &[u8], chunk_counter: u64) -> Output {
    let mut cv = BLAKE3_IV;
    let mut blocks_compressed: u32 = 0;
    let mut offset = 0usize;

    while chunk.len().saturating_sub(offset) > BLOCK_LEN {
        let start_flag = if blocks_compressed == 0 {
            CHUNK_START
        } else {
            0
        };
        let words = words_from_block(&chunk[offset..offset + BLOCK_LEN]);
        let compressed = compress(&cv, &words, chunk_counter, BLOCK_LEN as u32, start_flag);
        cv = [
            compressed[0],
            compressed[1],
            compressed[2],
            compressed[3],
            compressed[4],
            compressed[5],
            compressed[6],
            compressed[7],
        ];
        blocks_compressed += 1;
        offset += BLOCK_LEN;
    }

    let start_flag = if blocks_compressed == 0 {
        CHUNK_START
    } else {
        0
    };
    let tail = &chunk[offset..];
    Output {
        input_cv: cv,
        block_words: words_from_block(tail),
        counter: chunk_counter,
        block_len: tail.len() as u32,
        flags: start_flag | CHUNK_END,
    }
}

/// Computes the canonical 32-byte `BLAKE3` digest of `input`.
pub fn blake3_hash(input: &[u8]) -> [u8; 32] {
    if input.len() <= CHUNK_LEN {
        return chunk_output(input, 0).root_hash_bytes();
    }

    let mut cv_stack: Vec<[u32; 8]> = Vec::new();
    let mut offset = 0usize;
    let mut chunk_counter: u64 = 0;

    while input.len() - offset > CHUNK_LEN {
        let mut new_cv =
            chunk_output(&input[offset..offset + CHUNK_LEN], chunk_counter).chaining_value();
        chunk_counter += 1;
        offset += CHUNK_LEN;

        let mut total_chunks = chunk_counter;
        while total_chunks & 1 == 0 {
            if let Some(left) = cv_stack.pop() {
                new_cv = parent_output(left, new_cv).chaining_value();
            }
            total_chunks >>= 1;
        }
        cv_stack.push(new_cv);
    }

    let mut output = chunk_output(&input[offset..], chunk_counter);
    while let Some(left) = cv_stack.pop() {
        output = parent_output(left, output.chaining_value());
    }
    output.root_hash_bytes()
}

/// Returns the lowercase 64-character hex `BLAKE3` digest of `input`.
pub fn blake3_hex(input: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = blake3_hash(input);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blake3_matches_official_test_vectors() {
        assert_eq!(
            blake3_hex(b""),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(
            blake3_hex(b"abc"),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        let two_chunks: Vec<u8> = (0..2048).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            blake3_hex(&two_chunks),
            "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"
        );
    }
}
