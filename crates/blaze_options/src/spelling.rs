//! Port of `net.starlark.java.spelling.SpellChecker`.

/// Spell checking: detect typos and make suggestions.
// Java: net/starlark/java/spelling/SpellChecker.java:24 SpellChecker
pub struct SpellChecker;

impl SpellChecker {
    // Java: net/starlark/java/spelling/SpellChecker.java:35 SpellChecker.editDistance
    /// Levenshtein distance between `s1` and `s2`, or -1 if it exceeds `max_edit_distance`.
    /// Works on UTF-16 code units like Java's `charAt`.
    pub fn edit_distance(s1: &str, s2: &str, max_edit_distance: i32) -> i32 {
        if s1 == s2 {
            return 0;
        }
        let s1: Vec<u16> = s1.encode_utf16().collect();
        let s2: Vec<u16> = s2.encode_utf16().collect();
        if (s1.len() as i32 - s2.len() as i32).abs() > max_edit_distance {
            return -1;
        }
        let mut row: Vec<i32> = (0..=s2.len() as i32).collect();
        for i in 1..=s1.len() {
            row[0] = i as i32;
            let mut best_in_the_row = row[0];
            let mut previous = i as i32 - 1;
            for j in 1..=s2.len() {
                let old = row[j];
                row[j] = (previous + if s1[i - 1] == s2[j - 1] { 0 } else { 1 })
                    .min(1 + row[j - 1].min(row[j]));
                previous = old;
                best_in_the_row = best_in_the_row.min(row[j]);
            }
            if best_in_the_row > max_edit_distance {
                return -1;
            }
        }
        let result = row[s2.len()];
        if result <= max_edit_distance {
            result
        } else {
            -1
        }
    }

    // Java: net/starlark/java/spelling/SpellChecker.java:78 SpellChecker.suggest
    /// The word most similar to `input` (ignoring case), or `None`; ties go to the first.
    pub fn suggest<I: IntoIterator<Item = S>, S: AsRef<str>>(
        input: &str,
        words: I,
    ) -> Option<String> {
        let mut best: Option<String> = None;
        let len = input.encode_utf16().count() as i32;
        let mut best_distance = 5.min((len + 1) / 2);
        let input = input.to_lowercase();
        for candidate in words {
            let candidate = candidate.as_ref();
            let d = Self::edit_distance(&input, &candidate.to_lowercase(), best_distance);
            if d >= 0 && d < best_distance {
                best_distance = d;
                best = Some(candidate.to_string());
            }
        }
        best
    }

    // Java: net/starlark/java/spelling/SpellChecker.java:97 SpellChecker.didYouMean
    /// Either "" or a suggestion such as ` (did you mean 'x'?)`.
    pub fn did_you_mean<I: IntoIterator<Item = S>, S: AsRef<str>>(input: &str, words: I) -> String {
        match Self::suggest(input, words) {
            None => String::new(),
            Some(s) => format!(" (did you mean '{}'?)", s),
        }
    }
}

#[cfg(test)]
mod tests {
    // Port of the JUnit class SpellCheckerTest, for this copy of SpellChecker (the
    // starlark-rust copy is tested in starlark_conformance/tests/patches.rs).
    use super::SpellChecker;

    // Java: src/test/java/net/starlark/java/spelling/SpellCheckerTest.java:31 SpellCheckerTest.assertDistance
    fn assert_distance(s1: &str, s2: &str, distance: i32) {
        assert_eq!(
            SpellChecker::edit_distance(s1, s2, 100),
            distance,
            "{s1} {s2}"
        );
        assert_eq!(
            SpellChecker::edit_distance(s1, s2, distance),
            distance,
            "{s1} {s2}"
        );

        // Symmetry
        assert_eq!(
            SpellChecker::edit_distance(s2, s1, 100),
            distance,
            "{s2} {s1}"
        );
        assert_eq!(
            SpellChecker::edit_distance(s2, s1, distance),
            distance,
            "{s2} {s1}"
        );
    }

    // Java: src/test/java/net/starlark/java/spelling/SpellCheckerTest.java:41 SpellCheckerTest.editDistance_1
    #[test]
    fn edit_distance_1() {
        // Deletion
        assert_distance("abcdef", "abdef", 1);
        assert_distance("abcdef", "abcde", 1);
        assert_distance("abcdef", "bcdef", 1);

        // Replacement
        assert_distance("abcdef", "_bcdef", 1);
        assert_distance("abcdef", "abc_ef", 1);
        assert_distance("abcdef", "abcde_", 1);

        // Insertion
        assert_distance("abcdef", "_abcdef", 1);
        assert_distance("abcdef", "abcd_ef", 1);
        assert_distance("abcdef", "abcdef_", 1);
    }

    // Java: src/test/java/net/starlark/java/spelling/SpellCheckerTest.java:59 SpellCheckerTest.editDistance_general
    #[test]
    fn edit_distance_general() {
        assert_distance("", "", 0);
        assert_distance("abcd", "abcd", 0);
        assert_distance("abcde", "", 5);
        assert_distance("abcde", "12345", 5);
        assert_distance("ab", "ba", 2);
        assert_distance("abba", "acca", 2);
        assert_distance("abaa", "aaca", 2);
        assert_distance("kitten", "sitting", 3);
        assert_distance("kitten kitten", "sitting sitting", 6);
        assert_distance("flaw", "lawn", 2);
    }

    // Java: src/test/java/net/starlark/java/spelling/SpellCheckerTest.java:73 SpellCheckerTest.editDistance_maxDistance
    #[test]
    fn edit_distance_max_distance() {
        assert_eq!(SpellChecker::edit_distance("kitten", "sitting", 0), -1);
        assert_eq!(SpellChecker::edit_distance("kitten", "sitting", 1), -1);
        assert_eq!(SpellChecker::edit_distance("kitten", "sitting", 2), -1);
        assert_eq!(SpellChecker::edit_distance("kitten", "sitting", 3), 3);
        assert_eq!(SpellChecker::edit_distance("kitten", "sitting", 4), 3);

        assert_eq!(SpellChecker::edit_distance("abcdefg", "s", 2), -1);
    }

    // Java: src/test/java/net/starlark/java/spelling/SpellCheckerTest.java:84 SpellCheckerTest.suggest
    #[test]
    fn suggest() {
        let dict = [
            "isalnum",
            "isalpha",
            "isdigit",
            "islower",
            "isupper",
            "find",
            "join",
            "range",
            "rsplit",
            "rstrip",
            "split",
            "splitlines",
            "startswith",
            "strip",
            "title",
            "upper",
            "x",
            "xyz",
        ];
        let suggest = |input: &str| SpellChecker::suggest(input, dict);

        assert_eq!(suggest("isdfit").as_deref(), Some("isdigit"));
        assert_eq!(suggest("rspit").as_deref(), Some("rsplit"));
        assert_eq!(suggest("IS_LOWER").as_deref(), Some("islower"));
        assert_eq!(suggest("sartwigh").as_deref(), Some("startswith"));
        assert_eq!(suggest("SplitAllLines").as_deref(), Some("splitlines"));
        assert_eq!(suggest("fird").as_deref(), Some("find"));
        assert_eq!(suggest("stip").as_deref(), Some("strip"));
        assert_eq!(suggest("isAln").as_deref(), Some("isalnum"));
        assert_eq!(suggest("targe").as_deref(), Some("range"));
        assert_eq!(suggest("rarget").as_deref(), Some("range"));
        assert_eq!(suggest("xyw").as_deref(), Some("xyz"));

        assert_eq!(suggest("target"), None);
        assert_eq!(suggest("isAl"), None);
        assert_eq!(suggest(""), None);
        assert_eq!(suggest("f"), None);
        assert_eq!(suggest("fir"), None);
        assert_eq!(suggest("wqevxc"), None);
        assert_eq!(suggest("ialsnuaip"), None);
        assert_eq!(suggest("xy"), None);
    }
}
