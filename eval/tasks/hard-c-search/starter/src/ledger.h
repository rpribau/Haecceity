#ifndef LEDGER_LEDGER_H
#define LEDGER_LEDGER_H

#include <stddef.h>

#include "category.h"
#include "date.h"
#include "money.h"
#include "payee.h"

#define LEDGER_MAX_ENTRIES 256

struct entry {
    struct date date;
    char payee[PAYEE_LEN];
    char category[CATEGORY_LEN];
    cents_t amount;
};

struct ledger {
    struct entry entries[LEDGER_MAX_ENTRIES];
    size_t count;
    /* Lines that were not a valid entry (wrong field count, bad date or amount). */
    size_t skipped;
};

/* Loads CSV text with the columns date,payee,category,amount. A first line starting with
   "date," is a header. Blank lines are ignored; malformed lines are counted in `skipped`. */
void ledger_load(struct ledger *l, const char *csv_text);

#endif
