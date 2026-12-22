//! Ports of `skyframe/PatternExpandingError.java` and `pkgcache/ParsingFailedEvent.java`: the
//! events posted when a target pattern of the command line fails to parse or to expand. Defined
//! in blaze_sky_loading (`SkyframeTargetPatternEvaluator` there posts them as well); this path
//! keeps the one type for every poster and subscriber.

pub use blaze_sky_loading::pattern_expanding_error::{ParsingFailedEvent, PatternExpandingError};
