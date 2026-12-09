// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fractional position keys (docs/design.md §8.3): the order among siblings is a string that
//! sorts between its two neighbours, so inserting never renumbers anything. Keys are base-62
//! digits (`0-9A-Za-z`, which sort in byte order) and never end in `0`, so there is always room
//! between two different keys. Equal keys, which two devices inserting at the same place make,
//! sort by record id.

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> Option<usize> {
    DIGITS.iter().position(|&d| d == c)
}

/// True for a key this module could have made: base-62 digits, not empty, not ending in `0`.
pub fn is_valid(key: &str) -> bool {
    !key.is_empty() && !key.ends_with('0') && key.bytes().all(|c| digit(c).is_some())
}

/// A key that sorts after `before` and before `after`; `None` is the start or the end of the list.
/// A neighbour that isn't a valid key is treated as missing, and when `after` doesn't sort after
/// `before` (equal keys from concurrent inserts) the key goes right after `before`.
pub fn between(before: Option<&str>, after: Option<&str>) -> String {
    let before = before.filter(|k| is_valid(k)).unwrap_or("");
    match after.filter(|k| is_valid(k) && *k > before) {
        Some(after) => midpoint(before.as_bytes(), Some(after.as_bytes())),
        None => append(before.as_bytes()),
    }
}

/// `k` keys in order after `before` and before `after` (as [`between`] takes them), for `k` new
/// siblings in a row: spread over the room between, so their keys stay a few characters long
/// however many there are.
pub fn spread(before: Option<&str>, after: Option<&str>, k: usize) -> Vec<String> {
    let before = before.filter(|k| is_valid(k));
    let mut out = Vec::with_capacity(k);
    match after.filter(|a| is_valid(a) && Some(*a) > before) {
        Some(after) => fill(before.map(str::to_string), after, k, &mut out),
        // The last one where a single key would go, the others spread before it.
        None if k > 0 => {
            let last = between(before, None);
            fill(before.map(str::to_string), &last, k - 1, &mut out);
            out.push(last);
        }
        None => {}
    }
    out
}

/// Pushes `k` keys between `lo` and `hi` onto `out`, halving the room for each.
fn fill(lo: Option<String>, hi: &str, k: usize, out: &mut Vec<String>) {
    if k == 0 {
        return;
    }
    let mid = between(lo.as_deref(), Some(hi));
    let left = (k - 1) / 2;
    fill(lo, &mid, left, out);
    out.push(mid.clone());
    fill(Some(mid), hi, k - 1 - left, out);
}

/// The next key after `before` with no upper bound: `before` counted up by one in its last
/// digit, or, once it is all `z`, made twice as long. Appending n times gives keys of about
/// log₆₂ n characters, never ending in `0`.
fn append(before: &[u8]) -> String {
    let mut digits: Vec<usize> = before.iter().filter_map(|&c| digit(c)).collect();
    if digits.is_empty() {
        return "V".to_string();
    }
    let mut i = digits.len();
    let carried = loop {
        if i == 0 {
            break false;
        }
        i -= 1;
        if digits[i] + 1 < DIGITS.len() {
            digits[i] += 1;
            break true;
        }
        digits[i] = 0;
    };
    if !carried {
        let n = before.len();
        return format!("{}{}1", String::from_utf8_lossy(before), "0".repeat(n - 1));
    }
    let last = digits.len() - 1;
    if digits[last] == 0 {
        digits[last] = 1;
    }
    digits.iter().map(|&d| char::from(DIGITS[d])).collect()
}

/// A key between `a` and `b` (`b` is `None` for "no upper bound"). Needs `a < b`, and neither may
/// end in `0`; `a` may be empty.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> String {
    if let Some(b) = b {
        // Skip the common prefix, reading `a` as padded with zeros.
        let n = b
            .iter()
            .enumerate()
            .take_while(|&(i, &c)| a.get(i).copied().unwrap_or(b'0') == c)
            .count();
        if n > 0 {
            let rest = midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..]));
            return format!("{}{rest}", String::from_utf8_lossy(&b[..n]));
        }
    }
    let da = a.first().and_then(|&c| digit(c)).unwrap_or(0);
    let db = b
        .and_then(|b| b.first())
        .and_then(|&c| digit(c))
        .unwrap_or(DIGITS.len());
    if db - da > 1 {
        return char::from(DIGITS[(da + db).div_ceil(2)]).to_string();
    }
    match b {
        Some(b) if b.len() > 1 => char::from(b[0]).to_string(),
        _ => format!(
            "{}{}",
            char::from(DIGITS[da]),
            midpoint(a.get(1..).unwrap_or(&[]), None)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(before: Option<&str>, after: Option<&str>) -> String {
        let key = between(before, after);
        assert!(is_valid(&key), "{key:?} is not a valid key");
        if let Some(b) = before {
            assert!(key.as_str() > b, "{key:?} should sort after {b:?}");
        }
        if let Some(a) = after {
            assert!(key.as_str() < a, "{key:?} should sort before {a:?}");
        }
        key
    }

    #[test]
    fn the_first_key_is_in_the_middle() {
        assert_eq!(check(None, None), "V");
    }

    #[test]
    fn keys_go_before_after_and_between() {
        check(Some("V"), None);
        check(None, Some("V"));
        check(Some("V"), Some("W"));
        check(Some("V"), Some("V1"));
        check(Some("1"), Some("2"));
        check(None, Some("1"));
        check(None, Some("01"));
        check(None, Some("001"));
        check(Some("z"), None);
        check(Some("zz"), None);
        check(Some("Vz"), Some("W"));
        check(Some("V"), Some("V01"));
    }

    #[test]
    fn appending_and_prepending_many_times_keeps_order() {
        let mut keys = vec![check(None, None)];
        for _ in 0..200 {
            let last = keys.last().unwrap().clone();
            keys.push(check(Some(&last), None));
            let first = keys[0].clone();
            keys.insert(0, check(None, Some(&first)));
        }
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn appending_ten_thousand_times_keeps_keys_short() {
        let mut last = check(None, None);
        for _ in 0..10_000 {
            last = check(Some(&last), None);
        }
        assert!(last.len() <= 8, "{last:?}");
    }

    #[test]
    fn spread_gives_short_keys_in_order_between_the_neighbours() {
        for (before, after) in [
            (None, None),
            (Some("V"), None),
            (None, Some("V")),
            (Some("V"), Some("W")),
            (Some("zz"), None),
            (Some("W"), Some("V")),
        ] {
            for k in [0, 1, 2, 3, 61, 1000, 10_000] {
                let keys = spread(before, after, k);
                assert_eq!(keys.len(), k);
                let mut previous = before.map(str::to_string);
                for key in &keys {
                    assert!(is_valid(key), "{key:?}");
                    if let Some(p) = &previous {
                        assert!(key > p, "{key:?} after {p:?}");
                    }
                    previous = Some(key.clone());
                }
                if let (Some(last), Some(a)) = (keys.last(), after.filter(|a| before < Some(*a))) {
                    assert!(last.as_str() < a, "{last:?} before {a:?}");
                }
                let longest = keys.iter().map(String::len).max().unwrap_or(0);
                assert!(longest <= 8, "{before:?} {after:?} {k}: {longest}");
            }
        }
    }

    #[test]
    fn inserting_repeatedly_at_one_place_keeps_order() {
        let (mut lo, mut hi) = ("A".to_string(), "B".to_string());
        for i in 0..200 {
            let key = check(Some(&lo), Some(&hi));
            if i % 2 == 0 {
                lo = key;
            } else {
                hi = key;
            }
        }
    }

    #[test]
    fn equal_or_reversed_neighbours_put_the_key_after_before() {
        assert!(between(Some("V"), Some("V")).as_str() > "V");
        assert!(between(Some("W"), Some("V")).as_str() > "W");
    }

    #[test]
    fn invalid_neighbours_count_as_missing() {
        assert_eq!(between(Some(""), None), "V");
        assert_eq!(between(Some("V0"), None), "V");
        assert_eq!(between(Some("a-b"), None), "V");
        assert_eq!(between(None, Some("é")), "V");
        assert_eq!(between(None, Some("")), "V");
    }

    #[test]
    fn is_valid_rejects_empty_trailing_zero_and_other_characters() {
        assert!(is_valid("V"));
        assert!(is_valid("0V"));
        assert!(!is_valid(""));
        assert!(!is_valid("V0"));
        assert!(!is_valid("V V"));
    }
}
