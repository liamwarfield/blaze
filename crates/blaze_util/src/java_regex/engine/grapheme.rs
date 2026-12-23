//! `jdk.internal.util.regex.Grapheme` (JDK 25.0.2): extended grapheme cluster boundaries, for
//! `\X` and `\b{g}` (and `CANON_EQ`'s classes).
// Java (JDK): jdk/internal/util/regex/Grapheme.java Grapheme

use super::super::java_char as ch;
use super::matcher::{is_high_surrogate, is_low_surrogate, to_code_point};
use super::nodes::char_count;

const OTHER: usize = 0;
const CR: usize = 1;
const LF: usize = 2;
const CONTROL: usize = 3;
const EXTEND: usize = 4;
const ZWJ: usize = 5;
const RI: usize = 6;
const PREPEND: usize = 7;
const SPACINGMARK: usize = 8;
const L: usize = 9;
const V: usize = 10;
const T: usize = 11;
const LV: usize = 12;
const LVT: usize = 13;
const EXTENDED_PICTOGRAPHIC: usize = 14;
const FIRST_TYPE: usize = 0;
const LAST_TYPE: usize = 14;

/// `rules[t0][t1]`: whether there is a boundary between a char of type `t0` and one of `t1`.
// Java (JDK): jdk/internal/util/regex/Grapheme.java Grapheme.<clinit>
const RULES: [[bool; LAST_TYPE + 1]; LAST_TYPE + 1] = {
    let mut rules = [[true; LAST_TYPE + 1]; LAST_TYPE + 1];
    // GB 6, 7, 8
    rules[L][L] = false;
    rules[L][V] = false;
    rules[L][LV] = false;
    rules[L][LVT] = false;
    rules[LV][V] = false;
    rules[LV][T] = false;
    rules[V][V] = false;
    rules[V][T] = false;
    rules[LVT][T] = false;
    rules[T][T] = false;
    // GB 9, 9a, 9b
    let mut i = FIRST_TYPE;
    while i <= LAST_TYPE {
        rules[i][EXTEND] = false;
        rules[i][ZWJ] = false;
        rules[i][SPACINGMARK] = false;
        rules[PREPEND][i] = false;
        i += 1;
    }
    // GB 4, 5
    let mut i = FIRST_TYPE;
    while i <= LAST_TYPE {
        let mut j = CR;
        while j <= CONTROL {
            rules[i][j] = true;
            rules[j][i] = true;
            j += 1;
        }
        i += 1;
    }
    // GB 3
    rules[CR][LF] = false;
    // GB 11 (partially)
    rules[EXTENDED_PICTOGRAPHIC][EXTEND] = false;
    rules[EXTENDED_PICTOGRAPHIC][ZWJ] = false;
    rules
};

// Precomposed Korean syllable block.
const SYLLABLE_BASE: i32 = 0xAC00;
const LCOUNT: i32 = 19;
const VCOUNT: i32 = 21;
const TCOUNT: i32 = 28;
const NCOUNT: i32 = VCOUNT * TCOUNT; // 588
const SCOUNT: i32 = LCOUNT * NCOUNT; // 11172

/// `Character.codePointAt(src, i)`.
fn code_point_at(src: &[u16], i: i32) -> i32 {
    let c1 = i32::from(src[i as usize]);
    if is_high_surrogate(c1) && ((i + 1) as usize) < src.len() {
        let c2 = i32::from(src[(i + 1) as usize]);
        if is_low_surrogate(c2) {
            return to_code_point(c1, c2);
        }
    }
    c1
}

/// `nextBoundary(src, off, limit)`: the index of the next grapheme cluster boundary after `off`
/// (at most `limit`).
// Java (JDK): jdk/internal/util/regex/Grapheme.java Grapheme.nextBoundary
pub(crate) fn next_boundary(src: &[u16], off: i32, limit: i32) -> i32 {
    // Objects.checkFromToIndex(off, limit, src.length())
    if off < 0 || off > limit || limit as usize > src.len() {
        panic!(
            "java.lang.IndexOutOfBoundsException: Range [{off}, {limit}) out of bounds for length {}",
            src.len()
        );
    }
    let mut ch0 = code_point_at(src, off);
    let mut ret = off + char_count(ch0);
    // Track state for UAX #29 rules GB11 (emoji ZWJ) and GB12/13 (regional indicator pairs).
    let mut t0 = get_type(ch0);
    let mut ri_count = if t0 == RI { 1 } else { 0 };
    let mut gb11 = t0 == EXTENDED_PICTOGRAPHIC;
    while ret < limit {
        let ch1 = code_point_at(src, ret);
        let t1 = get_type(ch1);

        // GB9c
        if ch::is_indic_conjunct_break_consonant(ch0) {
            let advance = check_indic_conjunct_break(src, ret, limit);
            if advance >= 0 {
                ret += advance;
                continue;
            }
        }

        if gb11 && t0 == ZWJ && t1 == EXTENDED_PICTOGRAPHIC {
            // rule GB11: no break inside an emoji ZWJ sequence
        } else if ri_count % 2 == 1 && t0 == RI && t1 == RI {
            // rules GB12/GB13: regional indicators pair up
        } else if RULES[t0][t1] {
            if ret > off {
                break;
            } else {
                gb11 = t1 == EXTENDED_PICTOGRAPHIC;
                ri_count = 0;
            }
        }

        ri_count += if t1 == RI { 1 } else { 0 };
        ch0 = ch1;
        t0 = t1;
        ret += char_count(ch1);
    }
    ret
}

/// `isExcludedSpacingMark(cp)`.
// Java (JDK): jdk/internal/util/regex/Grapheme.java Grapheme.isExcludedSpacingMark
fn is_excluded_spacing_mark(cp: i32) -> bool {
    cp == 0x102B
        || cp == 0x102C
        || cp == 0x1038
        || (0x1062..=0x1064).contains(&cp)
        || (0x1067..=0x106D).contains(&cp)
        || cp == 0x1083
        || (0x1087..=0x108C).contains(&cp)
        || cp == 0x108F
        || (0x109A..=0x109C).contains(&cp)
        || cp == 0x1A61
        || cp == 0x1A63
        || cp == 0x1A64
        || cp == 0xAA7B
        || cp == 0xAA7D
}

/// `getType(cp)`: the grapheme cluster break type.
// Java (JDK): jdk/internal/util/regex/Grapheme.java Grapheme.getType
fn get_type(cp: i32) -> usize {
    if cp < 0x007F {
        // ASCII
        if cp < 32 {
            // C0 range (below U+0020)
            if cp == 0x000D {
                return CR;
            }
            if cp == 0x000A {
                return LF;
            }
            return CONTROL;
        }
        return OTHER;
    }

    if ch::is_extended_pictographic(cp) {
        return EXTENDED_PICTOGRAPHIC;
    }

    let ty = ch::get_type(cp);
    match ty {
        ch::UNASSIGNED
        | ch::CONTROL
        | ch::LINE_SEPARATOR
        | ch::PARAGRAPH_SEPARATOR
        | ch::SURROGATE => {
            // NOTE: Default_Ignorable_Code_Point is not CONTROL here: the case of UNASSIGNED
            // falls through to CONTROL except for U+0378.
            if ty == ch::UNASSIGNED && cp == 0x0378 {
                return OTHER;
            }
            CONTROL
        }
        ch::FORMAT => {
            if cp == 0x200C || (0xE0020..=0xE007F).contains(&cp) {
                return EXTEND;
            }
            if cp == 0x200D {
                return ZWJ;
            }
            if (0x0600..=0x0605).contains(&cp)
                || cp == 0x06DD
                || cp == 0x070F
                || cp == 0x0890
                || cp == 0x0891
                || cp == 0x08E2
                || cp == 0x110BD
                || cp == 0x110CD
            {
                return PREPEND;
            }
            CONTROL
        }
        ch::NON_SPACING_MARK | ch::ENCLOSING_MARK => {
            // NOTE: Other_Grapheme_Extend characters are not included
            EXTEND
        }
        ch::COMBINING_SPACING_MARK => {
            if is_excluded_spacing_mark(cp) {
                return OTHER;
            }
            // NOTE: Grapheme_Cluster_Break=Extend in Unicode 9.0 does not include all of
            // SpacingMarks
            SPACINGMARK
        }
        ch::OTHER_SYMBOL => {
            if (0x1F1E6..=0x1F1FF).contains(&cp) {
                return RI;
            }
            OTHER
        }
        ch::MODIFIER_LETTER | ch::MODIFIER_SYMBOL => {
            // Extend per the UCD file GraphemeBreakProperty.txt, although UAX #29's
            // table does not name these code points.
            if cp == 0xFF9E || cp == 0xFF9F || (0x1F3FB..=0x1F3FF).contains(&cp) {
                return EXTEND;
            }
            OTHER
        }
        ch::OTHER_LETTER => {
            if cp == 0x0E33 || cp == 0x0EB3 {
                return SPACINGMARK;
            }
            // Korean conjoining letters, U+1100..U+11FF
            if (0x1100..=0x11FF).contains(&cp) {
                if cp <= 0x115F {
                    return L;
                }
                if cp <= 0x11A7 {
                    return V;
                }
                return T;
            }
            // precomposed Korean syllable: LV or LVT by its index
            let sindex = cp - SYLLABLE_BASE;
            if (0..SCOUNT).contains(&sindex) {
                if sindex % TCOUNT == 0 {
                    return LV;
                }
                return LVT;
            }
            // Korean conjoining letters, extension block A
            if (0xA960..=0xA97C).contains(&cp) {
                return L;
            }
            // Korean conjoining letters, extension block B (and the listed others)
            if (0xD7B0..=0xD7C6).contains(&cp) || cp == 0x16D63 || (0x16D67..=0x16D6A).contains(&cp)
            {
                return V;
            }
            if (0xD7CB..=0xD7FB).contains(&cp) {
                return T;
            }
            // Prepend
            match cp {
                0x0D4E | 0x111C2 | 0x111C3 | 0x113D1 | 0x1193F | 0x11941 | 0x11A3A | 0x11A84
                | 0x11A85 | 0x11A86 | 0x11A87 | 0x11A88 | 0x11A89 | 0x11D46 | 0x11F02 => PREPEND,
                _ => OTHER,
            }
        }
        _ => OTHER,
    }
}

/// `checkIndicConjunctBreak(src, index, limit)`: the length of a `Linker`-joined conjunct
/// starting at `index` (GB9c), or -1.
// Java (JDK): jdk/internal/util/regex/Grapheme.java Grapheme.checkIndicConjunctBreak
fn check_indic_conjunct_break(src: &[u16], index: i32, limit: i32) -> i32 {
    let mut linker_found = false;
    let mut advance = 0;
    while index + advance < limit {
        let ch1 = code_point_at(src, index + advance);
        advance += char_count(ch1);
        if ch::is_indic_conjunct_break_linker(ch1) {
            linker_found = true;
        } else if ch::is_indic_conjunct_break_consonant(ch1) {
            if linker_found {
                return advance;
            } else {
                break;
            }
        } else if !ch::is_indic_conjunct_break_extend(ch1) {
            break;
        }
    }
    -1
}
