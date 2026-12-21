#include "parser.h"
#include "loader.h"

#include <string.h>

int load_config(const char *text, struct kv_store *store, struct parse_error *err) {
    char line[256];
    int lineno = 0;
    kv_init(store);
    while (*text != '\0') {
        const char *nl = strchr(text, '\n');
        size_t len = nl ? (size_t)(nl - text) : strlen(text);
        lineno++;
        if (len >= sizeof line) {
            err->line = lineno;
            err->msg = "line too long";
            return -1;
        }
        memcpy(line, text, len);
        line[len] = '\0';
        if (!parse_line(line, store, err)) {
            err->line = lineno;
            return -1;
        }
        text += len + (nl ? 1 : 0);
    }
    return 0;
}
