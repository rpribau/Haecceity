#include "csv.h"

#include <stddef.h>

static void put(char *out, size_t *len, char c) {
    if (*len + 1 < CSV_FIELD_LEN) {
        out[(*len)++] = c;
    }
}

int csv_split(const char *line, char fields[][CSV_FIELD_LEN], int max_fields) {
    const char *p = line;
    int n = 0;
    while (n < max_fields) {
        char *out = fields[n];
        size_t len = 0;
        if (*p == '"') {
            p++;
            while (*p != '\0') {
                if (*p == '"') {
                    if (p[1] == '"') {
                        put(out, &len, '"');
                        p += 2;
                        continue;
                    }
                    p++;
                    break;
                }
                put(out, &len, *p++);
            }
        } else {
            while (*p != '\0' && *p != ',') {
                put(out, &len, *p++);
            }
        }
        out[len] = '\0';
        n++;
        if (*p != ',') {
            break;
        }
        p++;
    }
    return n;
}
