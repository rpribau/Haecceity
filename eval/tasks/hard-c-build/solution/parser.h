/* Line parser for the config format: `key = value`, `# comment` and blank lines. */
#ifndef PARSER_H
#define PARSER_H

#include <stdbool.h>

#include "kv.h"

struct parse_error {
    int line;
    const char *msg;
};

/* Parses one line into the store. Returns false and fills err->msg on a malformed line. */
bool parse_line(const char *line, struct kv_store *store, struct parse_error *err);

#endif
