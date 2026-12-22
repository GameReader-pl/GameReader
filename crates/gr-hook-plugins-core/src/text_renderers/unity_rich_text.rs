//! Unity rich text (UGUI `Text` and TextMeshPro markup) → the plain words a player reads.
//!
//! Only tag names Unity / TextMeshPro recognise are removed, so literal angle brackets in a
//! line (`<3`, `a < b`) survive. Whitespace runs, including the line breaks a text box wraps
//! with, collapse to one space and the ends are trimmed.

/// Tag names (lower-case) Unity UGUI or TextMeshPro treat as markup.
const TAGS: &[&str] = &[
    "align",
    "allcaps",
    "alpha",
    "b",
    "br",
    "color",
    "cspace",
    "font",
    "gradient",
    "i",
    "indent",
    "line-height",
    "line-indent",
    "link",
    "lowercase",
    "margin",
    "mark",
    "material",
    "mspace",
    "nobr",
    "noparse",
    "page",
    "pos",
    "quad",
    "rotate",
    "s",
    "size",
    "smallcaps",
    "sprite",
    "strikethrough",
    "style",
    "sub",
    "sup",
    "u",
    "uppercase",
    "voffset",
    "width",
];

/// Strip rich-text tags and normalize whitespace.
pub fn to_plain(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let tag = tail
            .find('>')
            .and_then(|close| tag_name(&tail[1..close]).map(|name| (close, name)));
        match tag {
            Some((close, name)) => {
                // `<br>` breaks a line; keep the words on either side apart.
                if name.eq_ignore_ascii_case("br") {
                    out.push(' ');
                }
                rest = &tail[close + 1..];
            }
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The tag name when `inner` (between `<` and `>`) is a known opening or closing tag.
fn tag_name(inner: &str) -> Option<&'static str> {
    let name = inner.strip_prefix('/').unwrap_or(inner);
    let name = name.split(['=', ' ', '/']).next().unwrap_or_default();
    TAGS.iter()
        .copied()
        .find(|tag| tag.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::to_plain;

    #[test]
    fn removes_known_tags_and_keeps_their_text() {
        assert_eq!(
            to_plain("Czysto <i>hipotetycznie</i>, <color=#ff0000>naprawdę</color>."),
            "Czysto hipotetycznie, naprawdę."
        );
        assert_eq!(to_plain("<b><size=20>Hej</size></b>"), "Hej");
        assert_eq!(to_plain("<SPRITE name=\"x\"/>Ok"), "Ok");
    }

    #[test]
    fn keeps_literal_angle_brackets() {
        assert_eq!(to_plain("I <3 you, a < b"), "I <3 you, a < b");
        assert_eq!(to_plain("<unknown>tag"), "<unknown>tag");
        assert_eq!(to_plain("dangling <i"), "dangling <i");
    }

    #[test]
    fn collapses_whitespace_and_line_breaks() {
        assert_eq!(to_plain("  one\n two<br>three\t "), "one two three");
        assert_eq!(to_plain(" \n "), "");
    }
}
