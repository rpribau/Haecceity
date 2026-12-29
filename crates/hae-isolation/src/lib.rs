//! T104: the isolation of the programs hae starts, on Linux. The policy is the one macOS gives to
//! Seatbelt (`hae_config::child::Policy`, built by `hae_core::isolation::policies`); here a small
//! supervisor stands between the program and the kernel instead (seccomp user notification,
//! Linux 5.14): it opens, renames, links and removes files for the program and refuses what
//! [`Judge`] refuses. `docs/bugs/T104-001.md` has the design and what was rejected.

mod judge;
pub use judge::{Judge, Kind};

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux;
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub use linux::run;

/// Nothing starts under a policy this build cannot hold.
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
pub fn run(
    _: hae_config::child::Policy,
    _: &[std::ffi::CString],
    _: &[std::ffi::CString],
) -> Result<std::convert::Infallible, String> {
    Err("not built for this system".into())
}
