//! Small text helpers shared by the parsers.

use unicode_normalization::UnicodeNormalization;

/// `encodeURIComponent`, exactly: everything but letters, digits and `-_.!~*'()`.
pub fn encode_uri_component(text: &str) -> String {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');
    utf8_percent_encode(text, KEEP).to_string()
}

/// A name reduced to what makes it the same name to a person: case and accents
/// ignored ("Éclair" is "eclair"). For comparing and sorting, never for showing.
pub fn folded(text: &str) -> String {
    text.nfd().filter(|character| !unicode_normalization::char::is_combining_mark(*character))
        .flat_map(char::to_lowercase).collect()
}

/// Orders names the way a person files them: case and accents ignored, and numbers
/// by value ("Part 2" before "Part 10").
pub fn natural_order(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b): (Vec<char>, Vec<char>) = (folded(a).chars().collect(), folded(b).chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |text: &[char], from: usize| (from..text.len()).find(|&at| !text[at].is_ascii_digit()).unwrap_or(text.len());
            let (end_a, end_b) = (run(&a, i), run(&b, j));
            let digits = |text: &[char], from: usize, to: usize| -> String {
                let all: String = text[from..to].iter().collect();
                let trimmed = all.trim_start_matches('0');
                trimmed.to_string()
            };
            let (number_a, number_b) = (digits(&a, i, end_a), digits(&b, j, end_b));
            // Without leading zeros, the longer number is the larger one.
            let order = number_a.len().cmp(&number_b.len()).then_with(|| number_a.cmp(&number_b));
            if order != Ordering::Equal { return order; }
            i = end_a;
            j = end_b;
        } else {
            if a[i] != b[j] { return a[i].cmp(&b[j]); }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn names_fold_and_sort_like_a_person_files_them() {
        assert_eq!(folded("Éclair ÀB"), "eclair ab");
        assert_eq!(natural_order("Part 2", "part 10"), Ordering::Less);
        assert_eq!(natural_order("a", "B"), Ordering::Less);
        assert_eq!(natural_order("Zoë", "zoe"), Ordering::Equal);
        assert_eq!(natural_order("x007", "x7"), Ordering::Equal);
        assert_eq!(natural_order("ab", "abc"), Ordering::Less);
        assert_eq!(encode_uri_component("a b/ä(1)"), "a%20b%2F%C3%A4(1)");
    }
}
