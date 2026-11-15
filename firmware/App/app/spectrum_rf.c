/* The spectrum's chip policy.  See App/app/spectrum_rf.h and docs/ra89r_spectrum.md.
 *
 * Device-header free: the decisions here are pure so they can be checked on a PC
 * (tools/test_spectrum.c).
 */
#include "app/spectrum_rf.h"

spectrum_chip_t spectrum_rf_next_chip(spectrum_chip_t chip)
{
    return (chip == SPECTRUM_CHIP_4815) ? SPECTRUM_CHIP_4829 : SPECTRUM_CHIP_4815;
}

uint16_t spectrum_rf_normalize_rssi(spectrum_chip_t chip, uint16_t raw)
{
    if (chip != SPECTRUM_CHIP_4815)
        return raw;

    return (uint16_t)((raw & 0x7Fu) * 4u);
}

uint8_t spectrum_rf_encode_chip(spectrum_chip_t chip)
{
    return (chip == SPECTRUM_CHIP_4815) ? (uint8_t)SPECTRUM_CHIP_4815
                                        : (uint8_t)SPECTRUM_CHIP_4829;
}

spectrum_chip_t spectrum_rf_decode_chip(uint8_t byte)
{
    return (byte == (uint8_t)SPECTRUM_CHIP_4815) ? SPECTRUM_CHIP_4815
                                                 : SPECTRUM_CHIP_4829;
}

static bool above(uint32_t f, uint32_t split) { return f >= split; }

bool spectrum_rf_route_changed(uint32_t prev_f, uint32_t f,
                               uint32_t rx_split, uint32_t pa_split)
{
    return above(prev_f, rx_split) != above(f, rx_split) ||
           above(prev_f, pa_split) != above(f, pa_split);
}

bool spectrum_rf_store_erased(uint8_t data0)
{
    return data0 == 0xFFu;
}

void spectrum_rf_encode_trigger(uint16_t level, uint8_t *lo, uint8_t *hi)
{
    if (level == SPECTRUM_RF_TRIGGER_AUTO) {
        *lo = 0xFFu;
        *hi = 0xFFu;
        return;
    }
    if (level > 0x7FFFu)
        level = 0x7FFFu;
    *lo = (uint8_t)(level & 0xFFu);
    *hi = (uint8_t)(level >> 8);
}

uint16_t spectrum_rf_decode_trigger(uint8_t lo, uint8_t hi)
{
    if (hi <= 0x7Fu)
        return (uint16_t)(((uint16_t)hi << 8) | lo);
    return (lo == 0xFFu) ? SPECTRUM_RF_TRIGGER_AUTO : lo;
}
