#include "parser.h"

#include <ctype.h>
#include <string.h>

static void trim(char *s) {
    size_t len = strlen(s);
    while (len > 0 && isspace((unsigned char)s[len - 1])) {
        s[--len] = '\0';
    }
    size_t start = 0;
    while (s[start] != '\0' && isspace((unsigned char)s[start])) {
        start++;
    }
    memmove(s, s + start, len - start + 1);
}

bool parse_line(const char *line, struct kv_store *store, struct parse_error *err) {
    char buf[KV_KEY_LEN + KV_VALUE_LEN + 8];
    if (strlen(line) >= sizeof buf) {
        err->msg = "line too long";
        return false;
    }
    strcpy(buf, line);
    trim(buf);
    if (buf[0] == '\0' || buf[0] == '#') {
        return true;
    }
    char *eq = strchr(buf, '=');
    if (eq == NULL) {
        err->msg = "expected key = value";
        return false;
    }
    *eq = '\0';
    char *key = buf;
    char *value = eq + 1;
    trim(key);
    trim(value);
    if (key[0] == '\0') {
        err->msg = "empty key";
        return false;
    }
    if (kv_set(store, key, value) != 0) {
        err->msg = "key or value too long, or too many keys";
        return false;
    }
    return true;
}
