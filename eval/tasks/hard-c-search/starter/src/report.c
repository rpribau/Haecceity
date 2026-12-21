#include "report.h"

#include <stdlib.h>
#include <string.h>

#include "fmt.h"
#include "strbuf.h"

static struct category_total *row_for(struct report *r, const char *category) {
    for (size_t i = 0; i < r->nrows; i++) {
        if (strcmp(r->rows[i].category, category) == 0) {
            return &r->rows[i];
        }
    }
    if (r->nrows == REPORT_MAX_CATEGORIES) {
        return NULL;
    }
    struct category_total *row = &r->rows[r->nrows++];
    strcpy(row->category, category);
    row->total = 0;
    row->count = 0;
    return row;
}

static int by_name(const void *a, const void *b) {
    return strcmp(((const struct category_total *)a)->category, ((const struct category_total *)b)->category);
}

void report_month(const struct ledger *l, int year, int month, struct report *r) {
    memset(r, 0, sizeof *r);
    r->year = year;
    r->month = month;
    for (size_t i = 0; i < l->count; i++) {
        const struct entry *e = &l->entries[i];
        if (e->date.year != year || e->date.month != month) {
            continue;
        }
        struct category_total *row = row_for(r, e->category);
        if (row == NULL) {
            continue;
        }
        row->total += e->amount;
        row->count++;
        r->grand_total += e->amount;
    }
    qsort(r->rows, r->nrows, sizeof r->rows[0], by_name);
}

cents_t report_category_total(const struct report *r, const char *category) {
    for (size_t i = 0; i < r->nrows; i++) {
        if (strcmp(r->rows[i].category, category) == 0) {
            return r->rows[i].total;
        }
    }
    return 0;
}

char *report_render(const struct report *r) {
    struct strbuf sb;
    char money[FMT_MONEY_LEN];
    strbuf_init(&sb);
    strbuf_appendf(&sb, "Report %04d-%02d\n", r->year, r->month);
    for (size_t i = 0; i < r->nrows; i++) {
        fmt_money(r->rows[i].total, money);
        strbuf_appendf(&sb, "%-16s %3d %12s\n", r->rows[i].category, r->rows[i].count, money);
    }
    fmt_money(r->grand_total, money);
    strbuf_appendf(&sb, "%-16s %3s %12s\n", "TOTAL", "", money);
    return sb.data;
}
