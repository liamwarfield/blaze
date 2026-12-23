//! Port of `lib/util/HashCodes.java`: Java hash codes of several objects.
//!
//! The arguments are the objects' Java `hashCode()`s (0 for null, `hashObject`); each overload
//! of `hashObjects` is the same expression `h_n + 31 * (h_{n-1} + 31 * (... (h1 + 31)))`, which
//! is Horner's scheme from 1 in 32-bit wrapping arithmetic.

// PORT: skipped (rust-idiom): a private constructor of a static-only class: HashCodes.HashCodes

/// `HashCodes.MULTIPLIER`.
// Java: com/google/devtools/build/lib/util/HashCodes.java:37 HashCodes.MULTIPLIER
pub const MULTIPLIER: i32 = 31;

/// `hashObject(obj)`: the object's `hashCode()`, or 0 for null.
// Java: com/google/devtools/build/lib/util/HashCodes.java:42 HashCodes.hashObject
pub fn hash_object(hash_code: Option<i32>) -> i32 {
    hash_code.unwrap_or(0)
}

/// `hashObjects(o1, ..., on)` for 2 to 8 objects, given their `hashObject` values.
// Java: com/google/devtools/build/lib/util/HashCodes.java:46 HashCodes.hashObjects
// Java: com/google/devtools/build/lib/util/HashCodes.java:52 HashCodes.hashObjects
// Java: com/google/devtools/build/lib/util/HashCodes.java:59 HashCodes.hashObjects
// Java: com/google/devtools/build/lib/util/HashCodes.java:68 HashCodes.hashObjects
// Java: com/google/devtools/build/lib/util/HashCodes.java:84 HashCodes.hashObjects
// Java: com/google/devtools/build/lib/util/HashCodes.java:106 HashCodes.hashObjects
// Java: com/google/devtools/build/lib/util/HashCodes.java:133 HashCodes.hashObjects
pub fn hash_objects(hashes: &[i32]) -> i32 {
    assert!(
        (2..=8).contains(&hashes.len()),
        "HashCodes.hashObjects has overloads for 2 to 8 objects"
    );
    hashes
        .iter()
        .fold(1i32, |acc, h| MULTIPLIER.wrapping_mul(acc).wrapping_add(*h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not a Java test: the expressions of the 2- and 3-object overloads written out as in Java.
    #[test]
    fn matches_the_java_expressions() {
        let (h1, h2, h3) = (7, -123_456_789, i32::MAX);
        assert_eq!(
            hash_objects(&[h1, h2]),
            h2.wrapping_add(MULTIPLIER.wrapping_mul(h1.wrapping_add(MULTIPLIER)))
        );
        assert_eq!(
            hash_objects(&[h1, h2, h3]),
            h3.wrapping_add(MULTIPLIER.wrapping_mul(
                h2.wrapping_add(MULTIPLIER.wrapping_mul(h1.wrapping_add(MULTIPLIER)))
            ))
        );
        // Guava's Objects.hashCode / Arrays.hashCode is the same scheme.
        assert_eq!(hash_objects(&[1, 2]), 31 * (31 + 1) + 2);
        assert_eq!(hash_object(None), 0);
        assert_eq!(hash_object(Some(5)), 5);
    }

    // Port of the JUnit test HashCodesTest. Its @TestParameter booleans (which arguments are
    // null) are looped over inside each test.

    use crate::profiler::java_hash_order::string_hash_code;

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:26 HashCodesTest.O_1
    const O_1: &str = "one";
    const O_2: &str = "two";
    const O_3: &str = "three";
    const O_4: &str = "four";
    const O_5: &str = "five";

    /// `Objects.hash(values...)`, i.e. `Arrays.hashCode(Object[])`: from 1, each element's
    /// `Objects.hashCode` (0 for null) added after multiplying by 31, in wrapping arithmetic.
    // Java (JDK): java/util/Objects.java:125 Objects.hash
    // Java (JDK): jdk/internal/util/ArraysSupport.java:320 ArraysSupport.hashCode
    fn objects_hash(values: &[Option<&str>]) -> i32 {
        values.iter().fold(1i32, |result, v| {
            31i32
                .wrapping_mul(result)
                .wrapping_add(v.map_or(0, string_hash_code))
        })
    }

    /// `HashCodes.hashObject` of each value, the arguments [`hash_objects`] takes.
    fn hashes(values: &[Option<&str>]) -> Vec<i32> {
        values
            .iter()
            .map(|v| hash_object(v.map(string_hash_code)))
            .collect()
    }

    /// Every way of replacing some of `objects` by null, as the boolean test parameters do.
    fn with_nulls<'a>(objects: &[&'a str]) -> Vec<Vec<Option<&'a str>>> {
        (0..1u32 << objects.len())
            .map(|mask| {
                objects
                    .iter()
                    .enumerate()
                    .map(|(i, o)| if mask & (1 << i) != 0 { None } else { Some(*o) })
                    .collect()
            })
            .collect()
    }

    fn assert_same_as_objects_hash(objects: &[&str]) {
        let cases = with_nulls(objects);
        assert_eq!(cases.len(), 1 << objects.len());
        for values in cases {
            assert_eq!(
                hash_objects(&hashes(&values)),
                objects_hash(&values),
                "{values:?}"
            );
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:33 HashCodesTest.hashObject_returnsHashCode
    #[test]
    fn hash_object_returns_hash_code() {
        assert_eq!(
            hash_object(Some(string_hash_code(O_1))),
            string_hash_code(O_1)
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:38 HashCodesTest.hashNull_returnsZero
    #[test]
    fn hash_null_returns_zero() {
        assert_eq!(hash_object(None), 0);
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:43 HashCodesTest.hashTwoObjects_sameAsObjectsHash
    #[test]
    fn hash_two_objects_same_as_objects_hash() {
        assert_same_as_objects_hash(&[O_1, O_2]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:51 HashCodesTest.hashThreeObjects_sameAsObjectsHash
    #[test]
    fn hash_three_objects_same_as_objects_hash() {
        assert_same_as_objects_hash(&[O_1, O_2, O_3]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:62 HashCodesTest.hashFourObjects_sameAsObjectsHash
    #[test]
    fn hash_four_objects_same_as_objects_hash() {
        assert_same_as_objects_hash(&[O_1, O_2, O_3, O_4]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/HashCodesTest.java:75 HashCodesTest.hashFiveObjects_sameAsObjectsHash
    #[test]
    fn hash_five_objects_same_as_objects_hash() {
        assert_same_as_objects_hash(&[O_1, O_2, O_3, O_4, O_5]);
    }
}
