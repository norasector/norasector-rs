// SPDX-License-Identifier: GPL-3.0-or-later
// Test driver only. The standalone executable links no C object files.
#include "../layout.h"
#include <stdint.h>
#include <stdio.h>
#include <string.h>

void synth_reset(void);
void synth(const uint16_t *);
void ambe(const uint8_t *);
void imbe(const uint8_t *);
void ldu(const uint8_t *, unsigned);
int ess_correct(uint8_t *);
void turbine_bch_init(void);
int turbine_nid(uint64_t);
void tdma_init(uint64_t);
void bursts(const uint8_t *, size_t);
void control(const uint8_t *, size_t);
_Alignas(16) uint32_t radio[RADIO_SIZE / 4];
uint64_t voice[MODEM_SIZE / 8];

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "line %d: %s failed\n", __LINE__, #expr); \
    return 1; \
} } while (0)

int main(void) {
    turbine_bch_init();
    const uint64_t word = UINT64_C(0x3ab7d1a86803eeb4);
    CHECK(turbine_nid(word) == 0x3ab7);
    CHECK(turbine_nid(word ^ 1) == -1);
    for (int i = 1; i < 61; ++i) {
        CHECK(turbine_nid(word ^ (UINT64_C(15) << i)) == 0x3ab7);
        if (i < 60) CHECK(turbine_nid(word ^ (UINT64_C(31) << i)) == -1);
    }

    // Rotate a real control frame and split the two TSBKs across calls.
    FILE *f = fopen("../tests/data/p25.dibits", "r");
    CHECK(f);
    uint8_t frame[288];
    for (size_t i = 0; i < sizeof frame; ++i) {
        int d = fgetc(f) - '0';
        CHECK(d >= 0 && d <= 3);
        frame[i] = (uint8_t[]){1, 3, 0, 2}[d];
    }
    fclose(f);
    frame[85] ^= 1;
    for (size_t i = 0; i < sizeof frame; ++i) control(frame + i, 1);
    CHECK(radio[BLOCKS / 4] == 2 && radio[GRANTS / 4] == 1);

    for (int n = 1; n <= 14; ++n) {
        uint8_t data[44] = {0}, expected[44] = {0};
        for (int i = 0; i < n; ++i) data[(i * 13) % 44] = i + 3;
        CHECK(ess_correct(data) && !memcmp(data, expected, 44));
    }
    // Ten frames from OP25, then one protected AMBE codeword.
    synth_reset();
    uint16_t indices[] = {50, 11, 20, 233, 62, 17, 6, 3, 5};
    for (unsigned i = 0; i < 10; ++i) {
        indices[0] = 50 + i;
        synth(indices);
    }
    uint8_t cw[] = "003223130330122330112103101120310223";
    for (int i = 0; i < 36; ++i) cw[i] -= '0';
    synth_reset();
    cw[0] ^= 2;
    ambe(cw);

    // Same superframe, adjacent clear and protected slots. Only the first
    // produces a 4V burst. Pass one dibit at a time to exercise state.
    f = fopen("../tests/data/tdma.dibits", "r");
    CHECK(f);
    for (unsigned slot = 0; slot < 2; ++slot) {
        memset(radio, 0, sizeof radio);
        radio[GROUP / 4] = 100 + slot;
        radio[SLOT / 4] = slot;
        tdma_init(UINT64_C(0xbee003ab3a7));
        rewind(f);
        int c;
        while ((c = fgetc(f)) != EOF) {
            if (c < '0' || c > '3') continue;
            uint8_t d = c - '0';
            bursts(&d, 1);
        }
        CHECK(radio[SPEECH / 4] == (slot ? 0u : 1u));
        CHECK(radio[FRAMES / 4] == (slot ? 0u : 4u));
    }
    fclose(f);
    // Six IMBE frames from OP25 followed by clear and encrypted LDUs.
    uint8_t im[] = "101122122100120123301220222131103000331132120101233202130230223001223032";
    for (int i = 0; i < 72; ++i) im[i] -= '0';
    synth_reset();
    for (int i = 0; i < 6; ++i) imbe(im);
    f = fopen("../tests/data/ldu.dibits", "r");
    CHECK(f);
    memset(radio, 0, sizeof radio);
    radio[GROUP / 4] = 0x1234;
    char line[128];
    for (int i = 0; i < 4; ++i) {
        uint8_t data[784] = {0};
        CHECK(fgets(line, sizeof line, f));
        for (int j = 0; j < 120; ++j)
            data[144 + 92 * (j / 20) + j % 20] = line[j] - '0';
        data[144] ^= 3;
        ldu(data, (i & 1) ? 10 : 5);
        CHECK(radio[SPEECH / 4] == (i ? 2u : 1u));
    }
    fclose(f);
    return 0;
}
