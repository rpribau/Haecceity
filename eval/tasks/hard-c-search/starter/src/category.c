#include "category.h"

#include <ctype.h>
#include <string.h>

static const struct {
    const char *alias;
    const char *name;
} ALIASES[] = {
    {"office supplies", "office"},
    {"stationery", "office"},
    {"food", "meals"},
    {"restaurants", "meals"},
    {"taxi", "travel"},
    {"rail", "travel"},
};

void category_normalize(const char *in, char out[CATEGORY_LEN]) {
    while (isspace((unsigned char)*in)) {
        in++;
    }
    size_t len = 0;
    for (; in[len] != '\0' && len + 1 < CATEGORY_LEN; len++) {
        out[len] = (char)tolower((unsigned char)in[len]);
    }
    while (len > 0 && isspace((unsigned char)out[len - 1])) {
        len--;
    }
    out[len] = '\0';
    if (len == 0) {
        strcpy(out, "uncategorized");
        return;
    }
    for (size_t i = 0; i < sizeof ALIASES / sizeof ALIASES[0]; i++) {
        if (strcmp(out, ALIASES[i].alias) == 0) {
            strcpy(out, ALIASES[i].name);
            return;
        }
    }
}
