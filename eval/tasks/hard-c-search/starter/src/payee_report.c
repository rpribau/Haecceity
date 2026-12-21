#include "payee_report.h"

#include <string.h>

int payee_top_spender(const struct ledger *l, char out[PAYEE_LEN], cents_t *total) {
    int best = -1;
    cents_t best_total = 0;
    for (size_t i = 0; i < l->count; i++) {
        cents_t sum = 0;
        for (size_t j = 0; j < l->count; j++) {
            if (strcmp(l->entries[i].payee, l->entries[j].payee) == 0) {
                sum += l->entries[j].amount;
            }
        }
        cents_t mag = sum < 0 ? -sum : sum;
        if (best < 0 || mag > (best_total < 0 ? -best_total : best_total)) {
            best = (int)i;
            best_total = sum;
        }
    }
    if (best >= 0) {
        strcpy(out, l->entries[best].payee);
        *total = best_total;
    }
    return best;
}
