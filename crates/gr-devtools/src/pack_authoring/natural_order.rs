use std::cmp::Ordering;

// Compare digit runs without integer parsing (filenames may contain huge IDs).
pub(super) fn natural_cmp(mut a: &str, mut b: &str) -> Ordering {
    while !a.is_empty() && !b.is_empty() {
        let a_digits = a.bytes().take_while(u8::is_ascii_digit).count();
        let b_digits = b.bytes().take_while(u8::is_ascii_digit).count();
        if a_digits > 0 && b_digits > 0 {
            let x = a[..a_digits].trim_start_matches('0');
            let y = b[..b_digits].trim_start_matches('0');
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[a_digits..];
            b = &b[b_digits..];
        } else {
            let Some(x) = a.chars().next() else { break };
            let Some(y) = b.chars().next() else { break };
            let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            a = &a[x.len_utf8()..];
            b = &b[y.len_utf8()..];
        }
    }
    a.len().cmp(&b.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorts_numbered_exports_and_padded_ids() {
        let mut names = ["output1 (10)", "output1 (2)", "output1 (1)"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["output1 (1)", "output1 (2)", "output1 (10)"]);
        assert_eq!(natural_cmp("subtitle_000001", "subtitle_2"), Ordering::Less);
        assert_eq!(natural_cmp("ą2", "ą10"), Ordering::Less);
    }
}
