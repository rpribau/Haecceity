#include "fmt.h"

#include <stdio.h>
#include <string.h>

void fmt_money(cents_t amount, char out[FMT_MONEY_LEN]) {
    char digits[24];
    int negative = amount < 0;
    unsigned long v = negative ? (unsigned long)(-amount) : (unsigned long)amount;
    snprintf(digits, sizeof digits, "%lu", v / 100);
    size_t n = strlen(digits), pos = 0;
    if (negative) {
        out[pos++] = '-';
    }
    for (size_t i = 0; i < n; i++) {
        if (i > 0 && (n - i) % 3 == 0) {
            out[pos++] = ',';
        }
        out[pos++] = digits[i];
    }
    snprintf(out + pos, FMT_MONEY_LEN - pos, ".%02lu", v % 100);
}
