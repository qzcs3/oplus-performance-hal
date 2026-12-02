// The cross-platform half of the OPlus Performance HAL port.
//
// The node tables, the candidate-walk operations, the two memory walks and the
// parcelable serialisers live here so they are unit-testable on the host
// against one fake /proc tree. The binder-facing half (wire.rs / hal.rs) is an
// Android-only binary in src/bin/perf_service.rs.

pub mod core;
pub mod io_shim;
pub mod nodeconv;
pub mod nodes;
pub mod parcel;
pub mod parcelables;
// v1..v5 interface profile resolver. Host-testable (std only); the binder
// binary also includes it via #[path] in src/bin/perf_service.rs so hal.rs can
// gate the appended 170-175 transactions on the filesystem-detected profile.
pub mod perf_profile;
// Codes 170-175 (v4/v5 appended transactions): node formats and parsers, kept
// std-only here so cargo test --lib covers them; hal.rs calls into this crate.
pub mod perf_v4;
pub mod perf_v4_codec;