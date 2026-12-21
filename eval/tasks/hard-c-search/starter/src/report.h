#ifndef LEDGER_REPORT_H
#define LEDGER_REPORT_H

#include "ledger.h"

#define REPORT_MAX_CATEGORIES 32

struct category_total {
    char category[CATEGORY_LEN];
    cents_t total;
    int count;
};

struct report {
    int year;
    int month;
    struct category_total rows[REPORT_MAX_CATEGORIES];
    size_t nrows;
    cents_t grand_total;
};

/* Totals the entries of one month by category; rows are sorted by category name. */
void report_month(const struct ledger *l, int year, int month, struct report *r);
/* Total for one category, 0 if it has no entries that month. */
cents_t report_category_total(const struct report *r, const char *category);
/* Renders the report as text, one "category  count  total" row per line plus a TOTAL line.
   The caller frees the returned string. */
char *report_render(const struct report *r);

#endif
