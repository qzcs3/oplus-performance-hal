// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (ProcReqHal::writeToParcel: String, ProcReqItemHal[]).
package vendor.oplus.hardware.performance;

import vendor.oplus.hardware.performance.ProcReqItemHal;

@VintfStability
parcelable ProcReqHal {
    String proc;
    ProcReqItemHal[] items;
}
