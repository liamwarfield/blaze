//! `Character.codePointOf(name)` (JDK 25.0.2) for `\N{name}`.
// Java (JDK): java/lang/Character.java Character.codePointOf

/// `Character.codePointOf(name)`: `None` where Java throws `IllegalArgumentException`.
pub(crate) fn code_point_of(name: &str) -> Option<i32> {
    super::super::java_char::code_point_of(name)
}
