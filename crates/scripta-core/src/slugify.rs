//! Verbatim port of the slugify npm package as massCode invokes it:
//! `slugify(text, { lower: true, strict: true })` with the default `-`
//! replacement. NFC normalization is skipped because the charmap covers
//! the precomposed characters NFC produces.

use crate::slugify_charmap::charmap_lookup;

pub fn slugify_strict_lower(input: &str) -> String {
    // Per-character replacement: charmap entries equal to the replacement
    // character become spaces before stripping, exactly as upstream.
    let mut mapped = String::new();
    for ch in input.chars() {
        let replacement = charmap_lookup(ch);
        match replacement {
            Some("-") => mapped.push(' '),
            Some(text) => mapped.push_str(text),
            None => {
                if ch == '-' {
                    mapped.push(' ');
                } else {
                    mapped.push(ch);
                }
            }
        }
    }
    // strict: strip everything that is not ASCII alphanumeric or whitespace.
    let stripped: String = mapped
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || ch.is_whitespace())
        .collect();
    let trimmed = stripped.trim();
    // Collapse whitespace runs into the replacement character.
    let mut slug = String::new();
    let mut in_space = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !in_space {
                slug.push('-');
                in_space = true;
            }
        } else {
            slug.push(ch);
            in_space = false;
        }
    }
    slug.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::slugify_strict_lower;

    #[test]
    fn matches_slugify_npm_outputs() {
        // Values verified against slugify 1.6.x with lower+strict.
        assert_eq!(slugify_strict_lower("Héllo Wörld éèê äöü ß çñ øå"), "hello-world-eee-aou-ss-cn-oa");
        assert_eq!(slugify_strict_lower("Привет мир"), "privet-mir");
        assert_eq!(slugify_strict_lower("chocolate♥"), "chocolatelove");
        assert_eq!(slugify_strict_lower("100% sure!"), "100percent-sure");
        assert_eq!(slugify_strict_lower("foo bar_baz+qux"), "foo-barbazqux");
        assert_eq!(slugify_strict_lower(""), "");
        assert_eq!(slugify_strict_lower("dollar $ bill"), "dollar-dollar-bill");
        assert_eq!(slugify_strict_lower("a–b"), "a-b");
    }
}
