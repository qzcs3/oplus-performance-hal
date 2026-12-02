// perf_profile.rs - Interface profile resolver for OplusPerf (V1..V5).
//
// v1 -> v5 is strictly append-only (verified against ColorOS 17 donor
// vendor.oplus.hardware.performance-V5-ndk.so):
//   * codes 1..=169: frozen V1 base
//   * codes 170..=174: V2..V4 appended methods
//   * code  175:       V5 appended method (writeHoraeQmi)
//
// The profile decides the reserved getInterfaceVersion / getInterfaceHash
// answers and which appended codes are accepted. No system property is used:
// the signal is the VINTF manifest version and the presence of the versioned
// NDK backend library on the filesystem.

use std::path::Path;
use std::sync::OnceLock;

pub const V1_HASH: &str = "a1051705ca91eedbba19076e9adacaae43014172";
pub const V2_HASH: &str = "acb8b4f9dbecfc3818e1b9e0e203b191d2ba7648";
pub const V3_HASH: &str = "1793a46921374981ed904d7581de10c119cca919";
pub const V4_HASH: &str = "6a6f34d4515f604c20473b63e9ccc7a379be93c3";
pub const V5_HASH: &str = "ae5dbae1f1d35dcb2c795c46ea9d9950f813e739";

pub const MANIFEST_ODM: &str = "/odm/etc/vintf/manifest/manifest_performance_aidl.xml";
pub const MANIFEST_VENDOR: &str = "/vendor/etc/vintf/manifest/manifest_performance_aidl.xml";
pub const V4_LIB_ODM: &str = "/odm/lib64/vendor.oplus.hardware.performance-V4-ndk.so";
pub const V4_LIB_VENDOR: &str = "/vendor/lib64/vendor.oplus.hardware.performance-V4-ndk.so";
pub const V4_LIB_SYSTEM: &str = "/system/lib64/vendor.oplus.hardware.performance-V4-ndk.so";
pub const V5_LIB_ODM: &str = "/odm/lib64/vendor.oplus.hardware.performance-V5-ndk.so";
pub const V5_LIB_VENDOR: &str = "/vendor/lib64/vendor.oplus.hardware.performance-V5-ndk.so";
pub const V5_LIB_SYSTEM: &str = "/system/lib64/vendor.oplus.hardware.performance-V5-ndk.so";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    V1,
    V2,
    V3,
    V4,
    V5,
    /// No usable filesystem signal: stay on the frozen v1 base rather than
    /// claiming appended methods we cannot prove are present.
    Unknown,
}

impl Profile {
    pub fn version(self) -> i32 {
        match self {
            Self::V1 | Self::Unknown => 1,
            Self::V2 => 2,
            Self::V3 => 3,
            Self::V4 => 4,
            Self::V5 => 5,
        }
    }

    pub fn hash(self) -> &'static str {
        match self {
            Self::V1 | Self::Unknown => V1_HASH,
            Self::V2 => V2_HASH,
            Self::V3 => V3_HASH,
            Self::V4 => V4_HASH,
            Self::V5 => V5_HASH,
        }
    }

    /// Codes 170-174 are legal on V4 and V5 backends.
    pub fn appended_enabled(self) -> bool {
        matches!(self, Self::V4 | Self::V5)
    }

    /// Code 175 (writeHoraeQmi) is legal only on V5 backends.
    pub fn v5_enabled(self) -> bool {
        self == Self::V5
    }
}

/// Pure resolver for the unit tests.
///
/// `manifest_version` is the `<version>` parsed from whichever VINTF manifest
/// exists; `v4_lib` / `v5_lib` indicate whether a V4/V5 NDK backend is present
/// on disk.
pub fn profile_from(manifest_version: Option<i32>, v4_lib: bool, v5_lib: bool) -> Profile {
    if v5_lib || manifest_version == Some(5) {
        Profile::V5
    } else if v4_lib || manifest_version == Some(4) {
        Profile::V4
    } else {
        match manifest_version {
            Some(3) => Profile::V3,
            Some(2) => Profile::V2,
            Some(1) => Profile::V1,
            _ => Profile::Unknown,
        }
    }
}

fn version_from(text: &str) -> Option<i32> {
    let start = text.find("<version>")? + "<version>".len();
    let end = start + text[start..].find("</version>")?;
    text[start..end].trim().parse::<i32>().ok()
}

/// Read the filesystem signals.
pub fn detect() -> Profile {
    let manifest_version = [MANIFEST_ODM, MANIFEST_VENDOR]
        .iter()
        .find(|p| Path::new(p).exists())
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| version_from(&text));

    let v5_lib = [V5_LIB_ODM, V5_LIB_VENDOR, V5_LIB_SYSTEM]
        .iter()
        .any(|p| Path::new(p).exists());

    let v4_lib = [V4_LIB_ODM, V4_LIB_VENDOR, V4_LIB_SYSTEM]
        .iter()
        .any(|p| Path::new(p).exists());

    profile_from(manifest_version, v4_lib, v5_lib)
}

static CURRENT: OnceLock<Profile> = OnceLock::new();

pub fn current() -> &'static Profile {
    CURRENT.get_or_init(detect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_layout_stays_v1() {
        let p = profile_from(Some(1), false, false);
        assert_eq!(p.version(), 1);
        assert_eq!(p.hash(), V1_HASH);
        assert!(!p.appended_enabled());
        assert!(!p.v5_enabled());
    }

    #[test]
    fn v4_manifest_or_lib_selects_v4() {
        let a = profile_from(Some(4), false, false);
        let b = profile_from(None, true, false);
        assert_eq!(a, Profile::V4);
        assert_eq!(b, Profile::V4);
        assert_eq!(a.version(), 4);
        assert_eq!(a.hash(), V4_HASH);
        assert!(a.appended_enabled());
        assert!(!a.v5_enabled());
    }

    #[test]
    fn v5_manifest_or_lib_selects_v5_and_takes_precedence() {
        let a = profile_from(Some(5), false, false);
        let b = profile_from(None, true, true);
        let c = profile_from(Some(4), true, true);
        assert_eq!(a, Profile::V5);
        assert_eq!(b, Profile::V5);
        assert_eq!(c, Profile::V5);
        assert_eq!(a.version(), 5);
        assert_eq!(a.hash(), V5_HASH);
        assert!(a.appended_enabled());
        assert!(a.v5_enabled());
    }

    #[test]
    fn intermediate_versions_keep_their_hashes() {
        assert_eq!(profile_from(Some(2), false, false).hash(), V2_HASH);
        assert_eq!(profile_from(Some(3), false, false).hash(), V3_HASH);
        assert!(!profile_from(Some(3), false, false).appended_enabled());
        assert!(!profile_from(Some(3), false, false).v5_enabled());
    }

    #[test]
    fn no_signals_default_to_frozen_v1() {
        let p = profile_from(None, false, false);
        assert_eq!(p, Profile::Unknown);
        assert_eq!(p.version(), 1);
        assert_eq!(p.hash(), V1_HASH);
        assert!(!p.appended_enabled());
        assert!(!p.v5_enabled());
    }
}
