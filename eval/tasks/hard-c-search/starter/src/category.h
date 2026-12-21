#ifndef LEDGER_CATEGORY_H
#define LEDGER_CATEGORY_H

#include <stddef.h>

#define CATEGORY_LEN 32

/* Normalizes a category: trims, lowercases, and maps known aliases
   ("office supplies" -> "office", "food" / "restaurants" -> "meals", "taxi" -> "travel").
   An empty category becomes "uncategorized". */
void category_normalize(const char *in, char out[CATEGORY_LEN]);

#endif
