// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (ProcMemStatRet::writeToParcel: int32 status, ProcMemStat[] arrMs).
package vendor.oplus.hardware.performance;

import vendor.oplus.hardware.performance.ProcMemStat;

@VintfStability
parcelable ProcMemStatRet {
    int status;
    ProcMemStat[] arrMs;
}
