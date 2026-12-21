#ifndef LOADER_H
#define LOADER_H

#include "kv.h"
#include "parser.h"

/* Loads a whole config text (lines separated by '\n') into store.
   Returns 0 on success; on error returns -1 and fills err with the 1-based line number. */
int load_config(const char *text, struct kv_store *store, struct parse_error *err);

#endif
