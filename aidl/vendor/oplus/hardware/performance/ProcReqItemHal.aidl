// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (ProcReqItemHal::writeToParcel: String, String, int32).
package vendor.oplus.hardware.performance;

@VintfStability
parcelable ProcReqItemHal {
    String key;
    String label;
    int uploadType;
}
