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
    let after = after.filter(|k| is_valid(k) && *k > before);
    midpoint(before.as_bytes(), after.map(str::as_bytes))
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
