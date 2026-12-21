#include "money.h"

#include <ctype.h>
#include <math.h>
#include <string.h>

bool money_parse(const char *s, cents_t *out) {
    bool negative = false;
    size_t len = strlen(s);
    if (len >= 2 && s[0] == '(' && s[len - 1] == ')') {
        negative = true;
        s++;
        len -= 2;
    } else if (len >= 1 && s[0] == '-') {
        negative = true;
        s++;
        len--;
    }
    cents_t whole = 0, frac = 0;
    int frac_digits = -1;
    bool any_digit = false;
    for (size_t i = 0; i < len; i++) {
        char c = s[i];
        if (c == ',' && frac_digits < 0) {
            continue;
        }
        if (c == '.' && frac_digits < 0) {
            frac_digits = 0;
            continue;
        }
        if (!isdigit((unsigned char)c)) {
            return false;
        }
        any_digit = true;
        if (frac_digits < 0) {
            whole = whole * 10 + (c - '0');
        } else if (frac_digits < 2) {
            frac = frac * 10 + (c - '0');
            frac_digits++;
        } else {
            return false;
        }
    }
    if (!any_digit) {
        return false;
    }
    if (frac_digits == 1) {
        frac *= 10;
    }
    *out = (whole * 100 + frac) * (negative ? -1 : 1);
    return true;
}

cents_t money_round(double cents) {
    return (cents_t)(cents < 0 ? ceil(cents - 0.5) : floor(cents + 0.5));
}

cents_t money_percent(cents_t amount, double percent) {
    return money_round((double)amount * percent / 100.0);
}
