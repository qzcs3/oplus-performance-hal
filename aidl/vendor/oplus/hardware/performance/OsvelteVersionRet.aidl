// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (OsvelteVersionRet::writeToParcel: 3x int32: status, major, minor).
package vendor.oplus.hardware.performance;

@VintfStability
parcelable OsvelteVersionRet {
    int status;
    int major;
    int minor;
}
