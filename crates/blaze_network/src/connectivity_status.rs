//! The connectivity of a service: a status category with a short warning, and text about the
//! service.

use std::fmt;

/// The kind of a [`ConnectivityStatus`]; each kind has a short warning.
// Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:20 ConnectivityStatus.Status
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    NoCredentials,
    NoNetwork,
    NotReachable,
    Ok,
}

impl Status {
    /// `shortWarning`: the warning every status of this kind shows.
    // Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:27 ConnectivityStatus.Status.shortWarning
    pub fn short_warning(self) -> &'static str {
        match self {
            Status::NoCredentials => "No credentials",
            Status::NoNetwork => "No internet connection",
            Status::NotReachable => "Service not reachable",
            Status::Ok => "",
        }
    }

    /// The enum constant's name (Java's `name()`).
    pub fn name(self) -> &'static str {
        match self {
            Status::NoCredentials => "NO_CREDENTIALS",
            Status::NoNetwork => "NO_NETWORK",
            Status::NotReachable => "NOT_REACHABLE",
            Status::Ok => "OK",
        }
    }
}

/// The names of the statuses other than OK, for texts that list them (option help).
// Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:39 ConnectivityStatus.FAILING_STATUSES
pub const FAILING_STATUSES: &str = "'NO_CREDENTIALS', 'NO_NETWORK', and 'NOT_REACHABLE'";

/// The connectivity status of a service.
// Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:18 ConnectivityStatus
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectivityStatus {
    /// Text about the service, shown after the short warning when not empty.
    // Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:43 ConnectivityStatus.serviceInfo
    pub service_info: String,
    // Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:46 ConnectivityStatus.status
    pub status: Status,
}

impl ConnectivityStatus {
    // Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:59 ConnectivityStatus.<init>
    pub fn new(status: Status, service_info: impl Into<String>) -> ConnectivityStatus {
        ConnectivityStatus {
            service_info: service_info.into(),
            status,
        }
    }
}

impl fmt::Display for ConnectivityStatus {
    // Java: com/google/devtools/build/lib/network/ConnectivityStatus.java:49 ConnectivityStatus.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.service_info.is_empty() {
            f.write_str(self.status.short_warning())
        } else {
            write!(f, "{}: {}", self.status.short_warning(), self.service_info)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_string_is_the_short_warning_then_the_service_info() {
        assert_eq!(ConnectivityStatus::new(Status::Ok, "").to_string(), "");
        assert_eq!(
            ConnectivityStatus::new(Status::NoCredentials, "forced connectivity failure")
                .to_string(),
            "No credentials: forced connectivity failure"
        );
        assert_eq!(
            ConnectivityStatus::new(Status::NotReachable, "").to_string(),
            "Service not reachable"
        );
    }
}
