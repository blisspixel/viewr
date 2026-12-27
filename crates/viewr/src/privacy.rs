//! Fail-closed process privacy boundaries that apply before application threads start.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsStr;

use crate::Error;

#[cfg(any(target_os = "linux", test))]
fn dbus_address_is_local(value: &OsStr) -> bool {
    let Some(value) = value.to_str() else {
        return false;
    };
    !value.is_empty()
        && value
            .split(';')
            .all(|address| !address.is_empty() && address.starts_with("unix:"))
}

#[cfg(target_os = "linux")]
fn validate_local_dbus_environment() -> Result<(), Error> {
    for name in ["DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS"] {
        if let Some(value) = std::env::var_os(name)
            && !dbus_address_is_local(&value)
        {
            return Err(Error::Platform(
                "Linux privacy boundary requires local Unix D-Bus transports".into(),
            ));
        }
    }
    Ok(())
}

/// Check the actual transport selected by zbus as well as the startup
/// environment. Pass the admitted address directly to the connection so
/// there is no second lookup between validation and use.
#[cfg(target_os = "linux")]
pub(crate) fn portal_connection_builder() -> Option<zbus::connection::Builder<'static>> {
    unix_bus_builder(zbus::Address::session().ok()?)
}

#[cfg(target_os = "linux")]
fn unix_bus_builder(address: zbus::Address) -> Option<zbus::connection::Builder<'static>> {
    matches!(address.transport(), zbus::address::Transport::Unix(_))
        .then(|| zbus::connection::Builder::address(address))
}

/// Which Internet-socket boundary the process installs before it does work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupBoundary {
    /// GUI, doctor, and every command except the explicit update check.
    DenyInternet,
    /// `viewr update` only. Children would inherit an Internet-socket deny and
    /// could not reach the official release page. The GUI never uses this.
    AllowExplicitUpdate,
}

/// Select the boundary from the already-parsed command.
#[must_use]
pub fn startup_boundary(explicit_update: bool) -> StartupBoundary {
    if explicit_update {
        StartupBoundary::AllowExplicitUpdate
    } else {
        StartupBoundary::DenyInternet
    }
}

/// Apply platform privacy boundaries before logging, workers, or GUI threads start.
///
/// # Errors
/// Returns [`Error::Platform`] if Linux exposes a non-local D-Bus transport or
/// if the kernel cannot install and verify the Internet-socket seccomp policy.
pub fn apply_startup_hardening() -> Result<(), Error> {
    apply_startup_boundary(StartupBoundary::DenyInternet)
}

/// Apply the boundary selected for this process.
///
/// # Errors
/// Returns [`Error::Platform`] when the selected boundary cannot be installed.
#[allow(
    clippy::unnecessary_wraps,
    reason = "Linux can reject the boundary; other platforms share this signature"
)]
pub fn apply_startup_boundary(boundary: StartupBoundary) -> Result<(), Error> {
    #[cfg(target_os = "linux")]
    {
        match boundary {
            StartupBoundary::DenyInternet => {
                validate_local_dbus_environment()?;
                viewr_seccomp::apply_application_internet_policy().map_err(|error| {
                    Error::Platform(format!(
                        "Linux privacy boundary could not deny Internet sockets: {error}"
                    ))
                })?;
                Ok(())
            }
            StartupBoundary::AllowExplicitUpdate => {
                validate_local_dbus_environment()?;
                Ok(())
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = boundary;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{StartupBoundary, dbus_address_is_local, startup_boundary};

    #[test]
    fn dbus_transport_validation_accepts_only_unix_domain_addresses() {
        for accepted in [
            "unix:path=/run/user/1000/bus",
            "unix:abstract=/tmp/dbus-address",
            "unix:path=/one;unix:path=/two",
        ] {
            assert!(dbus_address_is_local(OsStr::new(accepted)), "{accepted}");
        }
        for rejected in [
            "",
            "tcp:host=example.invalid,port=1234",
            "nonce-tcp:host=127.0.0.1,port=1234",
            "unixexec:path=/bin/false",
            "ibus:",
            "unix:path=/local;tcp:host=example.invalid,port=1234",
            ";unix:path=/local",
        ] {
            assert!(!dbus_address_is_local(OsStr::new(rejected)), "{rejected}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn portal_clients_only_build_from_parsed_unix_addresses() {
        for address in ["unix:path=/tmp/test-bus", "unix:abstract=viewr-tests"] {
            assert!(super::unix_bus_builder(address.parse().unwrap()).is_some());
        }
        let tcp = "tcp:host=localhost,port=1234".parse().unwrap();
        assert!(super::unix_bus_builder(tcp).is_none());
    }

    #[test]
    fn only_the_explicit_update_command_may_skip_internet_denial() {
        assert_eq!(startup_boundary(true), StartupBoundary::AllowExplicitUpdate);
        assert_eq!(startup_boundary(false), StartupBoundary::DenyInternet);
    }
}
