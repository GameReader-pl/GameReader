/// Removes Scribble `[tag]` markup, keeping the visible text. An unclosed `[` is kept.
pub fn strip_markup(raw: &str) -> String {
    let mut output = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(open) = rest.find('[') {
        output.push_str(&rest[..open]);
        let tag = &rest[open + 1..];
        let Some(close) = tag.find(']') else {
            output.push_str(&rest[open..]);
            return output.trim().to_owned();
        };
        rest = &tag[close + 1..];
    }
    output.push_str(rest);
    output.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_removed_but_visible_text_remains() {
        assert_eq!(
            strip_markup("[fnt_default][fa_center] My children... [#ffd1a8]"),
            "My children..."
        );
        assert_eq!(strip_markup("A [broken"), "A [broken");
    }
}
