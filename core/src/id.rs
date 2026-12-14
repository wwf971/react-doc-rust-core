//! ms_48 ids, as every id of react-doc (plugin/id-ms48.ts): a 64-bit number whose high 48 bits are
//! the unix time in milliseconds and whose low 16 bits are a random offset, written in base 36.
//! No prefix, no suffix; sorting ids sorts by creation time.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const OFFSET_BITS: u32 = 16;
const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

struct IdState {
    seed: u64,
    // the millisecond of the ids made last, and the offsets drawn in it
    time: u64,
    offset_list: Vec<u64>,
}

static STATE: Mutex<IdState> = Mutex::new(IdState { seed: 0, time: 0, offset_list: Vec::new() });

fn random16(state: &mut IdState) -> u64 {
    if state.seed == 0 {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        state.seed = nanos ^ ((std::process::id() as u64) << 32) ^ 0x9E37_79B9_7F4A_7C15;
        if state.seed == 0 {
            state.seed = 1;
        }
    }
    // xorshift64*
    let mut x = state.seed;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    state.seed = x;
    (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) & 0xFFFF
}

pub fn base36(mut number: u64) -> String {
    if number == 0 {
        return "0".to_string();
    }
    let mut out = Vec::new();
    while number > 0 {
        out.push(ALPHABET[(number % 36) as usize]);
        number /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// A new id; `is_used(id)`: true when the id exists already where it will be stored (another
/// offset is drawn until the id is free). Two ids of one process never are the same.
pub fn id_ms48_create_checked(is_used: &dyn Fn(&str) -> bool) -> String {
    loop {
        let value = {
            let mut state = STATE.lock().unwrap_or_else(|poison| poison.into_inner());
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
            if now != state.time {
                state.time = now;
                state.offset_list.clear();
            }
            if state.offset_list.len() >= 1 << OFFSET_BITS {
                // every offset of this millisecond is taken: the next one
                drop(state);
                std::thread::sleep(std::time::Duration::from_micros(200));
                continue;
            }
            let mut offset = random16(&mut state);
            while state.offset_list.contains(&offset) {
                offset = (offset + 1) & 0xFFFF;
            }
            state.offset_list.push(offset);
            (now << OFFSET_BITS) | offset
        };
        let id = base36(value);
        if !is_used(&id) {
            return id;
        }
    }
}

pub fn id_ms48_create() -> String {
    id_ms48_create_checked(&|_| false)
}

/// the millisecond time an id was created at
pub fn id_ms48_time_get(id: &str) -> Option<u64> {
    let mut value: u128 = 0;
    for character in id.chars() {
        value = value * 36 + character.to_digit(36)? as u128;
    }
    Some((value >> OFFSET_BITS) as u64)
}

/// digits and lowercase letters, 1 to 13 of them
pub fn id_ms48_is(text: &str) -> bool {
    !text.is_empty() && text.len() <= 13 && text.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_base36_and_carry_their_time() {
        let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        let id = id_ms48_create();
        assert!(id_ms48_is(&id), "{id}");
        assert!(id.len() == 11 || id.len() == 12, "{id}");
        let time = id_ms48_time_get(&id).unwrap();
        assert!(time >= before && time <= before + 1000);
        assert!(!id_ms48_is("A1"));
        assert!(!id_ms48_is(""));
        assert!(!id_ms48_is("w5j7ozoijzl--name"));
    }

    #[test]
    fn ids_of_one_process_differ() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..5000 {
            assert!(seen.insert(id_ms48_create()));
        }
    }
}
