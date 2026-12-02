// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (TaskWakeInfo::writeToParcel: int32 ret, ThreadInfo[] list).
package vendor.oplus.hardware.performance;

import vendor.oplus.hardware.performance.ThreadInfo;

@VintfStability
parcelable TaskWakeInfo {
    int ret;
    ThreadInfo[] list;
}
