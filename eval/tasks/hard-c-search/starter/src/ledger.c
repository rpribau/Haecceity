#include "ledger.h"

#include <string.h>

#include "csv.h"

static void load_line(struct ledger *l, const char *line) {
    char fields[CSV_MAX_FIELDS][CSV_FIELD_LEN];
    int n = csv_split(line, fields, CSV_MAX_FIELDS);
    struct entry e;
    if (n != 4 || !date_parse(fields[0], &e.date) || !money_parse(fields[3], &e.amount) ||
        l->count == LEDGER_MAX_ENTRIES) {
        l->skipped++;
        return;
    }
    payee_canonical(fields[1], e.payee);
    category_normalize(fields[2], e.category);
    l->entries[l->count++] = e;
}

void ledger_load(struct ledger *l, const char *csv_text) {
    char line[256];
    int first = 1;
    l->count = 0;
    l->skipped = 0;
    while (*csv_text != '\0') {
        const char *nl = strchr(csv_text, '\n');
        size_t len = nl ? (size_t)(nl - csv_text) : strlen(csv_text);
        if (len > 0 && csv_text[len - 1] == '\r') {
            len--;
        }
        if (len >= sizeof line) {
            len = sizeof line - 1;
        }
        memcpy(line, csv_text, len);
        line[len] = '\0';
        if (len > 0 && !(first && strncmp(line, "date,", 5) == 0)) {
            load_line(l, line);
        }
        first = 0;
        csv_text = nl ? nl + 1 : csv_text + strlen(csv_text);
    }
}
