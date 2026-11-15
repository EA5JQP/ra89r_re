/* Host tests for the spectrum's chip policy (App/app/spectrum_rf.c).
 *
 *   gcc -std=c11 -I App -I App/driver tools/test_spectrum.c \
 *       App/app/spectrum_rf.c -o /tmp/test_spectrum
 *
 * spectrum_rf.c is device-header free, so this links nothing else: the chip
 * toggle, the RSSI normalization and the persisted-byte encoding are checked on a
 * PC, without a radio.
 */
#include <stdio.h>
#include <stdbool.h>

#include "app/spectrum_rf.h"

static int failures;

static void check(bool ok, const char *what)
{
    printf("[%s] %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok)
        failures++;
}

int main(void)
{
    /* The in-screen toggle flips between the two chips. */
    check(spectrum_rf_next_chip(SPECTRUM_CHIP_4829) == SPECTRUM_CHIP_4815,
          "toggle 4829 -> 4815");
    check(spectrum_rf_next_chip(SPECTRUM_CHIP_4815) == SPECTRUM_CHIP_4829,
          "toggle 4815 -> 4829");

    /* The BK4815's 7-bit RSSI is scaled into the BK4829's 9-bit range. */
    check(spectrum_rf_normalize_rssi(SPECTRUM_CHIP_4829, 0x1234) == 0x1234,
          "4829 rssi unchanged");
    check(spectrum_rf_normalize_rssi(SPECTRUM_CHIP_4815, 0x40) == 0x100,
          "4815 rssi x4");
    check(spectrum_rf_normalize_rssi(SPECTRUM_CHIP_4815, 0x7F) == 508,
          "4815 rssi full scale -> 508");
    check(spectrum_rf_normalize_rssi(SPECTRUM_CHIP_4815, 0xFF) == 508,
          "4815 rssi masked to 7 bits");

    /* The persisted byte round-trips; anything else decodes to 4829. */
    check(spectrum_rf_decode_chip(spectrum_rf_encode_chip(SPECTRUM_CHIP_4829)) == SPECTRUM_CHIP_4829,
          "4829 round-trips");
    check(spectrum_rf_decode_chip(spectrum_rf_encode_chip(SPECTRUM_CHIP_4815)) == SPECTRUM_CHIP_4815,
          "4815 round-trips");
    check(spectrum_rf_decode_chip(0xFF) == SPECTRUM_CHIP_4829, "invalid byte -> 4829");
    check(spectrum_rf_decode_chip(2) == SPECTRUM_CHIP_4829, "removed Both byte -> 4829");
    check(spectrum_rf_decode_chip(3) == SPECTRUM_CHIP_4829, "out-of-range byte -> 4829");
    check(spectrum_rf_encode_chip((spectrum_chip_t)9) == 0, "invalid chip -> 0");

    /* B1: a BK4829 sweep re-routes at either split, not at a fixed 280 MHz. */
    {
        const uint32_t rx = 23000000u, pa = 28000000u;
        check(spectrum_rf_route_changed(22500000u, 23500000u, rx, pa), "cross 230 rx split");
        check(spectrum_rf_route_changed(27500000u, 28500000u, rx, pa), "cross 280 pa split");
        check(spectrum_rf_route_changed(23500000u, 22500000u, rx, pa), "cross 230 downward");
        check(!spectrum_rf_route_changed(23100000u, 27900000u, rx, pa), "230..280 no change");
        check(!spectrum_rf_route_changed(14500000u, 14502500u, rx, pa), "same side no change");
        check(spectrum_rf_route_changed(22999999u, 23000000u, rx, pa), "split itself is above");
        check(spectrum_rf_route_changed(17900000u, 18100000u, 18000000u, pa), "RxSplt 180");
    }

    /* B4: an erased store keeps the defaults; any real save is not erased. */
    check(spectrum_rf_store_erased(0xFF), "0xFF data0 = erased");
    check(!spectrum_rf_store_erased((14u << 4) | (3u << 2) | 2u), "max valid save not erased");
    check(!spectrum_rf_store_erased(0x00), "zero save not erased");

    /* B5: the trigger keeps its high bits; old saves decode as before. */
    {
        static const uint16_t levels[] = { 0, 4, 150, 254, 255, 256, 260, 376, 508, 511 };
        uint8_t lo, hi;
        bool ok = true;

        for (unsigned n = 0; n < sizeof levels / sizeof levels[0]; n++) {
            spectrum_rf_encode_trigger(levels[n], &lo, &hi);
            if (spectrum_rf_decode_trigger(lo, hi) != levels[n])
                ok = false;
        }
        check(ok, "trigger 0..511 round-trips (255 and 260 included)");

        spectrum_rf_encode_trigger(SPECTRUM_RF_TRIGGER_AUTO, &lo, &hi);
        check(lo == 0xFF && hi == 0xFF, "auto encodes 0xFF/0xFF");
        check(spectrum_rf_decode_trigger(lo, hi) == SPECTRUM_RF_TRIGGER_AUTO, "auto round-trips");
        check(spectrum_rf_decode_trigger(0xFF, 0xFF) == SPECTRUM_RF_TRIGGER_AUTO,
              "old save auto (erased Data[5]) -> auto");
        check(spectrum_rf_decode_trigger(150, 0xFF) == 150, "old save 150 -> 150");
        check(spectrum_rf_decode_trigger(150, 0x80) == 150, "garbage high byte ignored");
    }

    if (failures) {
        printf("\n%d failure(s)\n", failures);
        return 1;
    }
    printf("\nall spectrum_rf checks passed\n");
    return 0;
}
