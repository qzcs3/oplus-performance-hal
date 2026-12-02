// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (ThreadInfo::writeToParcel: 7x int32).
package vendor.oplus.hardware.performance;

@VintfStability
parcelable ThreadInfo {
    int pid;
    int tid;
    int sourcePid;
    int utils;
    int nice;
    int wakeCnt;
    int totalWakeCnt;
}
