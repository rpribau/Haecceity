#include "payee.h"

#include <ctype.h>
#include <string.h>

static const char *SUFFIXES[] = {", Inc.", " Inc.", " Inc", " Ltd", " LLC", " GmbH"};

void payee_canonical(const char *in, char out[PAYEE_LEN]) {
    size_t len = 0;
    int pending_space = 0;
    for (; *in != '\0'; in++) {
        if (isspace((unsigned char)*in)) {
            pending_space = len > 0;
            continue;
        }
        if (pending_space && len + 1 < PAYEE_LEN) {
            out[len++] = ' ';
        }
        pending_space = 0;
        if (len + 1 < PAYEE_LEN) {
            out[len++] = *in;
        }
    }
    out[len] = '\0';
    for (size_t i = 0; i < sizeof SUFFIXES / sizeof SUFFIXES[0]; i++) {
        size_t sl = strlen(SUFFIXES[i]);
        if (len > sl && strcmp(out + len - sl, SUFFIXES[i]) == 0) {
            out[len - sl] = '\0';
            return;
        }
    }
}
