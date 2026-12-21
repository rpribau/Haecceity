#ifndef LEDGER_PAYEE_REPORT_H
#define LEDGER_PAYEE_REPORT_H

#include "ledger.h"

/* Index of the payee with the largest absolute spend in the ledger, or -1 if empty.
   Payees are compared by their canonical name. */
int payee_top_spender(const struct ledger *l, char out[PAYEE_LEN], cents_t *total);

#endif
