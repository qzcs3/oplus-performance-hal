// Verified against ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so
// (ProcMemStat::writeToParcel: String, bool, char, 16x int32).
package vendor.oplus.hardware.performance;

@VintfStability
parcelable ProcMemStat {
    String comm;
    boolean is32bit;
    char oomScoreAdj;
    int nrFds;
    int uid;
    int pid;
    int ppid;
    int anon;
    int file;
    int shmem;
    int swap;
    int vss;
    int pss;
    int swapRss;
    int javaheap;
    int nativeheap;
    int ashmem;
    int dmabuf;
    int gpu;
}
