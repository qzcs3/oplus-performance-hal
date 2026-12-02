// Verified against ColorOS 17 vendor-oplus-hardware-performance-V1-service
// (readMMParameters / writeMMParameters: enum backed by int32, 0 = watermark_scale_factor).
package vendor.oplus.hardware.performance;

@VintfStability
@Backing(type="int")
enum MmWatermarkScale {
    WATERMARK_SCALE_FACTOR = 0,
}
